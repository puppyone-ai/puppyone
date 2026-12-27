//! Structured file diffs for Changes and History: the product's
//! `getWorkspaceGitFileDiff` / `getWorkspaceGitCommitDetail` (`parseGitPatch`,
//! `buildUntrackedFileDiff`, `deriveGitRevisionSpecs`). Git CLI only, paths as
//! literal pathspecs; no presentation.
mod patch_paths;
mod revisions;
mod working;
use super::docx_redline::cache::{Cache, Key};
use revisions::Admitted;

use super::git::{self, git_read as git};
use std::{path::Path, sync::atomic::AtomicBool};

/// `GIT_DETAIL_MAX_FILE_DIFF_LINES` / `GIT_DETAIL_MAX_TOTAL_DIFF_LINES`.
const MAX_FILE_LINES: usize = 900;
const MAX_TOTAL_LINES: usize = 4000;
/// `MAX_EDITOR_BYTES`: larger untracked files are summarised, not shown.
const MAX_UNTRACKED_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Hunk,
    Add,
    Remove,
    Context,
}
/// `GitDiffLine`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub text: String,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
}

/// `GitCommitChangeStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    Changed,
}

/// One side of a binary revision pair (`GitRevisionSide`, as far as the
/// summary shows it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Side {
    /// The file does not exist on this side.
    Missing,
    /// Its size, when Git could read it.
    Present(Option<u64>),
    /// Known size, but bytes exceed the shared diff resource budget.
    SizeLimited(u64),
}

/// `GitFileDiff`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    pub old_path: Option<String>,
    pub status: Status,
    pub additions: Option<u32>,
    pub deletions: Option<u32>,
    pub binary: bool,
    pub lines: Vec<DiffLine>,
    pub truncated: bool,
    pub omitted_lines: u32,
    /// Before / after sizes, for binary files of a working-tree diff.
    pub revision: Option<(Side, Side)>,
    /// A Word document's redline of its revision pair (`docx-redline`), or
    /// why it could not be made.
    pub redline: Option<Result<super::docx_redline::Presentation, String>>,
}

/// `GitWorkingDiffScope` for local work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Unstaged,
    Staged,
    Untracked,
}

/// One workspace's successful Word models. Retiring the owner also retires
/// cache authority held by outstanding worker closures.
pub struct Reader {
    cache: Option<Cache>,
}
impl Default for Reader {
    fn default() -> Self {
        Self {
            cache: Some(Cache::default()),
        }
    }
}
impl Reader {
    fn uncached() -> Self {
        Self { cache: None }
    }
    pub fn invalidate(&self) {
        if let Some(cache) = &self.cache {
            cache.invalidate();
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn cache_usage(&self) -> (usize, usize) {
        self.cache.as_ref().map_or((0, 0), Cache::usage)
    }
}

/// `parseGitPatch`: files with numbered lines, capped per file and overall.
pub fn parse_patch(patch: &str) -> Vec<FileDiff> {
    let mut files = Vec::new();
    let mut current: Option<(FileDiff, u32, u32)> = None;
    let (mut old, mut new, mut total) = (0u32, 0u32, 0usize);
    let mut in_hunk = false;
    let finish = |files: &mut Vec<FileDiff>, current: Option<(FileDiff, u32, u32)>| {
        if let Some((mut file, additions, deletions)) = current {
            if !file.binary {
                file.additions = Some(additions);
                file.deletions = Some(deletions);
            }
            if file.old_path.as_deref() == Some(&file.path) {
                file.old_path = None;
            }
            file.truncated = file.omitted_lines > 0;
            files.push(file);
        }
    };
    for line in patch.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if let Some(body) = line.strip_prefix("diff --git ") {
            finish(&mut files, current.take());
            current = Some((header(body), 0, 0));
            (old, new) = (0, 0);
            in_hunk = false;
            continue;
        }
        let Some((file, additions, deletions)) = current.as_mut() else {
            continue;
        };
        let mut push = |file: &mut FileDiff, line: DiffLine| {
            if file.lines.len() >= MAX_FILE_LINES || total >= MAX_TOTAL_LINES {
                file.omitted_lines += 1;
            } else {
                file.lines.push(line);
                total += 1;
            }
        };
        let line_at = |n: u32| (n > 0).then_some(n);
        if line.starts_with("new file mode ") {
            file.status = Status::Added;
        } else if line.starts_with("deleted file mode ") {
            file.status = Status::Deleted;
        } else if let Some(from) = line.strip_prefix("rename from ") {
            file.old_path = Some(patch_paths::unquote(from));
            file.status = Status::Renamed;
        } else if let Some(to) = line.strip_prefix("rename to ") {
            file.path = patch_paths::unquote(to);
            file.status = Status::Renamed;
        } else if let Some(from) = line.strip_prefix("copy from ") {
            file.old_path = Some(patch_paths::unquote(from));
            file.status = Status::Copied;
        } else if let Some(to) = line.strip_prefix("copy to ") {
            file.path = patch_paths::unquote(to);
            file.status = Status::Copied;
        } else if !in_hunk && line.starts_with("--- ") {
            if let Some(path) = patch_paths::marker(&line[4..], "a/") {
                if file.status == Status::Deleted {
                    file.path = path;
                } else {
                    file.old_path = Some(path);
                }
            }
        } else if !in_hunk && line.starts_with("+++ ") {
            if let Some(path) = patch_paths::marker(&line[4..], "b/") {
                file.path = path;
            }
        } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
            file.binary = true;
        } else if line.starts_with("@@ ") {
            in_hunk = true;
            let (o, n) = hunk_start(line).unwrap_or((0, 0));
            (old, new) = (o, n);
            push(
                file,
                DiffLine {
                    kind: LineKind::Hunk,
                    text: line.to_owned(),
                    old_line: None,
                    new_line: None,
                },
            );
        } else if in_hunk && line.starts_with('+') {
            *additions += 1;
            push(
                file,
                DiffLine {
                    kind: LineKind::Add,
                    text: line[1..].to_owned(),
                    old_line: None,
                    new_line: line_at(new),
                },
            );
            new += 1;
        } else if in_hunk && line.starts_with('-') {
            *deletions += 1;
            push(
                file,
                DiffLine {
                    kind: LineKind::Remove,
                    text: line[1..].to_owned(),
                    old_line: line_at(old),
                    new_line: None,
                },
            );
            old += 1;
        } else if in_hunk && let Some(text) = line.strip_prefix(' ') {
            push(
                file,
                DiffLine {
                    kind: LineKind::Context,
                    text: text.to_owned(),
                    old_line: line_at(old),
                    new_line: line_at(new),
                },
            );
            old += 1;
            new += 1;
        }
    }
    finish(&mut files, current);
    files
}

/// `parseGitDiffHeader`: `a/<old> b/<new>`.
fn header(body: &str) -> FileDiff {
    let (old, path) = patch_paths::header(body);
    FileDiff {
        old_path: (!old.is_empty() && old != path).then_some(old),
        path,
        status: Status::Modified,
        additions: None,
        deletions: None,
        binary: false,
        lines: Vec::new(),
        truncated: false,
        omitted_lines: 0,
        revision: None,
        redline: None,
    }
}

/// `@@ -<old>[,n] +<new>[,n] @@`.
fn hunk_start(line: &str) -> Option<(u32, u32)> {
    let mut parts = line.split(' ');
    parts.next()?;
    let number = |part: &str, sign: char| -> Option<u32> {
        part.strip_prefix(sign)?.split(',').next()?.parse().ok()
    };
    let old = number(parts.next()?, '-')?;
    let new = number(parts.next()?, '+')?;
    Some((old, new))
}

/// `getWorkspaceGitFileDiff` for local work: the selected file (and the
/// source of a rename) in the index, the working tree, or untracked.
///
/// `path` and `old_path` are repository-relative; the opened folder sits at
/// `prefix` in the repository and reads never leave it.
pub fn file_diff(
    root: &Path,
    prefix: &str,
    path: &str,
    old_path: Option<&str>,
    scope: Scope,
    cancel: &AtomicBool,
) -> Result<Vec<FileDiff>, String> {
    Reader::uncached().file_diff(root, prefix, path, old_path, scope, cancel)
}
impl Reader {
    pub fn file_diff(
        &self,
        root: &Path,
        prefix: &str,
        path: &str,
        old_path: Option<&str>,
        scope: Scope,
        cancel: &AtomicBool,
    ) -> Result<Vec<FileDiff>, String> {
        git::coordinator::wait_for_reads(root, cancel)?;
        let outside = || crate::localization::t("native.git.pathOutside").to_owned();
        git::validate_path(path)?;
        let local = git::local(prefix, path).ok_or_else(outside)?;
        let old_local = match old_path {
            Some(old) => {
                git::validate_path(old)?;
                Some(git::local(prefix, old).ok_or_else(outside)?)
            }
            None => None,
        };
        if scope == Scope::Untracked {
            return untracked(self, root, path, local, cancel).map(|file| vec![file]);
        }
        let mut args = vec![
            "diff",
            "--find-renames",
            "--patch",
            "--unified=3",
            "--no-ext-diff",
            "--no-textconv",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ];
        if scope == Scope::Staged {
            args.push("--cached");
        }
        args.push("--");
        if let Some(old) = old_local.filter(|o| *o != local) {
            args.push(old);
        }
        args.push(local);
        let patch = git(root, &args, None, cancel)?;
        let mut files = parse_patch(&String::from_utf8_lossy(&patch));
        for file in files.iter_mut().filter(|f| f.binary) {
            file.revision = Some(binary_sides(root, prefix, file, scope, cancel));
        }
        for file in files.iter_mut().filter(|f| is_docx(&f.path)) {
            let before_path = file.old_path.as_deref().unwrap_or(&file.path);
            let before = (file.status != Status::Added).then(|| {
                Revision::Blob(if scope == Scope::Staged {
                    format!("HEAD:{before_path}")
                } else {
                    format!(":{before_path}")
                })
            });
            let after = (file.status != Status::Deleted).then(|| {
                if scope == Scope::Staged {
                    Revision::Blob(format!(":{}", file.path))
                } else {
                    Revision::Working(git::local(prefix, &file.path).map(str::to_owned))
                }
            });
            file.redline = Some(self.redline(root, &file.path, before, after, cancel));
        }
        working::check_cancel(cancel)?;
        Ok(files)
    }
}

/// `GIT_DIFF_REVISION_LIMITS.maxResourceBytes`; expanded XML has a separate budget.
const MAX_RESOURCE_BYTES: u64 = 25 * 1024 * 1024;

/// `docxRedlineContribution.match`: a Word (OpenXML) document.
fn is_docx(path: &str) -> bool {
    path.rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("docx"))
        && path.contains('.')
}

/// One side of a Word revision pair: a Git object, or the working file
/// (its path under the opened folder, if it is there).
enum Revision {
    Blob(String),
    Working(Option<String>),
}

impl Reader {
    fn redline(
        &self,
        root: &Path,
        path: &str,
        before: Option<Revision>,
        after: Option<Revision>,
        cancel: &AtomicBool,
    ) -> Result<super::docx_redline::Presentation, String> {
        self.model(
            root,
            path,
            Admitted::open(root, before, cancel)?,
            Admitted::open(root, after, cancel)?,
            cancel,
        )
    }
    fn model(
        &self,
        root: &Path,
        path: &str,
        before: Admitted,
        after: Admitted,
        cancel: &AtomicBool,
    ) -> Result<super::docx_redline::Presentation, String> {
        // Cache hits must still prove the currently admitted path has not
        // changed. Misses additionally validate after reading all bytes.
        before.validate(cancel)?;
        after.validate(cancel)?;
        let key = before
            .identity()
            .zip(after.identity())
            .map(|(before, after)| Key::new(root.to_path_buf(), path.into(), before, after));
        let build = || {
            let before = before.read(root, cancel)?;
            let after = after.read(root, cancel)?;
            working::check_cancel(cancel)?;
            super::docx_redline::build_cancellable(before.as_deref(), after.as_deref(), cancel)
        };
        let model = match (&self.cache, key) {
            (Some(cache), Some(key)) => cache.load(key, cancel, build),
            _ => build(),
        };
        working::check_cancel(cancel)?;
        model
    }
}

/// `getWorkspaceGitCommitDetail`: every file a commit changed.
pub fn commit_detail(root: &Path, id: &str, cancel: &AtomicBool) -> Result<Vec<FileDiff>, String> {
    Reader::uncached().commit_detail(root, id, cancel)
}
impl Reader {
    pub fn commit_detail(
        &self,
        root: &Path,
        id: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<FileDiff>, String> {
        git::coordinator::wait_for_reads(root, cancel)?;
        if !(4..=64).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Commit id must be a Git object id.".into());
        }
        let patch = git(
            root,
            &[
                "show",
                "--format=",
                "--find-renames",
                "--patch",
                "--unified=3",
                "--no-ext-diff",
                "--no-textconv",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                id,
            ],
            None,
            cancel,
        )?;
        let mut files = parse_patch(&String::from_utf8_lossy(&patch));
        // A root commit has no parent: its files are all added.
        let parent = git(
            root,
            &["rev-parse", "--verify", "--quiet", &format!("{id}^")],
            None,
            cancel,
        )
        .is_ok();
        for file in files.iter_mut().filter(|f| is_docx(&f.path)) {
            let before_path = file.old_path.as_deref().unwrap_or(&file.path);
            let before = (parent && file.status != Status::Added)
                .then(|| Revision::Blob(format!("{id}^:{before_path}")));
            let after = (file.status != Status::Deleted)
                .then(|| Revision::Blob(format!("{id}:{}", file.path)));
            file.redline = Some(self.redline(root, &file.path, before, after, cancel));
        }
        working::check_cancel(cancel)?;
        Ok(files)
    }
}

/// `buildUntrackedFileDiff`: every line added — the product splits on line
/// breaks, so a final newline shows as an empty last line.
fn untracked(
    reader: &Reader,
    root: &Path,
    path: &str,
    local: &str,
    cancel: &AtomicBool,
) -> Result<FileDiff, String> {
    let working = working::Revision::open(root, local, cancel)?;
    let size = working.as_ref().map(working::Revision::size);
    let mut file = FileDiff {
        path: path.to_owned(),
        old_path: None,
        status: Status::Added,
        additions: None,
        deletions: None,
        binary: true,
        lines: Vec::new(),
        truncated: false,
        omitted_lines: 0,
        revision: Some((Side::Missing, side_size(size))),
        redline: None,
    };
    let word = is_docx(path);
    let Some(working) = working else {
        if word {
            file.redline = Some(Err("The Word revision is not a regular file.".into()));
        }
        return Ok(file);
    };
    if word {
        file.redline = Some(reader.model(
            root,
            path,
            Admitted::Missing,
            Admitted::Working(Box::new(working)),
            cancel,
        ));
        working::check_cancel(cancel)?;
        return Ok(file);
    }
    if working.size() > MAX_UNTRACKED_BYTES {
        return Ok(file);
    }
    let bytes = working.read(MAX_UNTRACKED_BYTES, cancel)?;
    if bytes.len() as u64 > MAX_UNTRACKED_BYTES || bytes.contains(&0) {
        return Ok(file);
    }
    let text = String::from_utf8_lossy(&bytes);
    file.lines = text
        .split('\n')
        .enumerate()
        .map(|(i, line)| DiffLine {
            kind: LineKind::Add,
            text: line.strip_suffix('\r').unwrap_or(line).to_owned(),
            old_line: None,
            new_line: Some(i as u32 + 1),
        })
        .collect();
    working::check_cancel(cancel)?;
    file.binary = false;
    file.additions = Some(file.lines.len() as u32);
    file.deletions = Some(0);
    file.revision = None;
    Ok(file)
}

fn side_size(size: Option<u64>) -> Side {
    match size {
        Some(size) if size > MAX_RESOURCE_BYTES => Side::SizeLimited(size),
        size => Side::Present(size),
    }
}

/// `deriveGitRevisionSpecs` → sizes: unstaged compares the index with the
/// working tree, staged `HEAD` with the index.
fn binary_sides(
    root: &Path,
    prefix: &str,
    file: &FileDiff,
    scope: Scope,
    cancel: &AtomicBool,
) -> (Side, Side) {
    let before_path = file.old_path.as_deref().unwrap_or(&file.path);
    let blob = |spec: String| -> Side {
        let size = git(root, &["cat-file", "-s", &spec], None, cancel)
            .ok()
            .and_then(|out| String::from_utf8_lossy(&out).trim().parse().ok());
        side_size(size)
    };
    let before = if file.status == Status::Added {
        Side::Missing
    } else if scope == Scope::Staged {
        blob(format!("HEAD:{before_path}"))
    } else {
        blob(format!(":{before_path}"))
    };
    let after = if file.status == Status::Deleted {
        Side::Missing
    } else if scope == Scope::Staged {
        blob(format!(":{}", file.path))
    } else {
        // `HEAD:path` and `:path` name repository paths; the working file
        // is under the opened folder.
        side_size(
            git::local(prefix, &file.path)
                .and_then(|local| working::Revision::open(root, local, cancel).ok().flatten())
                .map(|revision| revision.size()),
        )
    };
    (before, after)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/source-control/integration/po_platform/git_diff.rs"]
mod integration_tests;
