//! Backlinks: which Markdown and CSV documents of a workspace link to a
//! document, and where. The reverse of navigation, built from the same
//! parts so that a backlink and the click that follows the link always
//! agree:
//!
//! - **Sources** are the `.md` / `.markdown` / `.csv` files of the
//!   workspace listing ([`WorkspaceFiles`]), at most [`MAX_SOURCES`] of
//!   them, each at most [`MAX_SOURCE_BYTES`].
//! - **Extraction** reads Markdown with the editor's own parse
//!   ([`markdown::scan`]: no links in code fences or inline code) and CSV
//!   cells whose whole value is a reference ([`super::parse_intent`]).
//! - **Resolution** goes through the [`ReferenceIndex`] links resolve
//!   against: a Markdown link through [`markdown::workspace_destination`],
//!   a cell through [`super::resolve`]. Only targets that exist count;
//!   an ambiguous name counts for the document the click would open.
//!
//! Parsing is the expensive part and depends only on a file's content, so
//! the parse results ([`SourceCache`]) are kept by path with the file's
//! [`FileStamp`] and a content hash; a new listing re-reads only what
//! changed (a moved file keeps its stamp, so its parse moves unread), and a
//! rename, a new or a deleted file only re-resolves
//! ([`BacklinkIndex::resolve`]). Reading is the host's job, off the UI
//! thread ([`refresh`]'s `read`).
use super::{FileStamp, Reference, ReferenceContext, ReferenceIndex, WorkspaceFiles};
use crate::file_bench::viewers::{
    csv::{anchor, document as csv},
    markdown::{self, OutlineHeading},
};
use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    ops::Range,
    sync::Arc,
};

/// The most source documents one index reads; beyond it the index is
/// [`BacklinkIndex::truncated`].
pub const MAX_SOURCES: usize = 5_000;
/// Larger sources are skipped.
pub const MAX_SOURCE_BYTES: u64 = 2 * 1024 * 1024;
/// An excerpt's length, in characters.
pub const EXCERPT_CHARS: usize = 160;
/// How much of an excerpt comes before the linking text when the line is
/// too long to show whole.
const EXCERPT_LEAD: usize = 48;

/// What kind of document links from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceFormat {
    Markdown,
    Csv,
}

impl SourceFormat {
    /// The format of a workspace path a backlink can come from.
    pub fn of(path: &str) -> Option<Self> {
        let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
        match extension.as_str() {
            "md" | "markdown" => Some(Self::Markdown),
            "csv" => Some(Self::Csv),
            _ => None,
        }
    }
}

/// Where in its source a link sits.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Location {
    /// A Markdown link: its 1-based line, and its source byte range.
    Text { line: usize, range: Range<usize> },
    /// A CSV cell: the 1-based data record number the row anchors count
    /// (the header record, when the table has one, is not counted) and its
    /// 1-based column.
    Cell { row: usize, column: usize },
}

impl Location {
    /// The CSV row anchor (`row=N&col=M`) that reveals a cell location.
    pub fn anchor(&self) -> Option<String> {
        match self {
            Self::Cell { row, column } => Some(anchor::fragment(*row, Some((*column, None)))),
            Self::Text { .. } => None,
        }
    }
}

/// A short piece of the source around a link: the line, or a CSV record's
/// cells, with the linking text at `emphasis` (a byte range of `text`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Excerpt {
    pub text: String,
    pub emphasis: Range<usize>,
}

/// How a link names its target, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Written {
    /// A Markdown link's authored target.
    Markdown { target: String, wiki: bool },
    /// A CSV cell's whole value.
    Cell(String),
}

/// One link of a source, before resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceLink {
    written: Written,
    pub location: Location,
    pub excerpt: Excerpt,
}

/// What one source says: its links, (Markdown) its heading outline and
/// (CSV) its header names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSource {
    pub format: SourceFormat,
    pub links: Vec<SourceLink>,
    pub headings: Vec<OutlineHeading>,
    /// A table's header cells, when its first record is a header.
    pub columns: Vec<String>,
}

/// A parse result and what it was parsed from.
#[derive(Clone, Debug)]
pub struct CachedSource {
    /// The stamp the listing had for the file when it was read (unknown for
    /// text taken from a save).
    pub stamp: FileStamp,
    /// The content's hash: a changed stamp with the same content keeps the
    /// parse.
    pub hash: u64,
    pub parsed: Arc<ParsedSource>,
}

/// Parse results by source path.
pub type SourceCache = HashMap<String, CachedSource>;

/// A document that links to another.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Backlink {
    /// The linking document's workspace path.
    pub source: String,
    pub location: Location,
    pub excerpt: Excerpt,
    /// What the link names in the target (`Note#Intro`, `data.csv#row=3`).
    pub fragment: Option<String>,
}

/// Every resolved backlink of a workspace, by target path.
#[derive(Debug, Default)]
pub struct BacklinkIndex {
    by_target: HashMap<String, Vec<Backlink>>,
    sources: Arc<SourceCache>,
    truncated: bool,
}

/// Read and parse one source's text (`None` for a path no backlink comes
/// from).
pub fn parse_source(path: &str, text: &str) -> Option<ParsedSource> {
    Some(match SourceFormat::of(path)? {
        SourceFormat::Markdown => {
            let scan = markdown::scan(text);
            let links = scan
                .links
                .into_iter()
                .map(|link| {
                    let line_start = text[..link.range.start].rfind('\n').map_or(0, |i| i + 1);
                    let line_end = text[link.range.start..]
                        .find('\n')
                        .map_or(text.len(), |i| link.range.start + i);
                    let line = &text[line_start..line_end];
                    let emphasis =
                        link.range.start - line_start..link.range.end.min(line_end) - line_start;
                    SourceLink {
                        written: Written::Markdown {
                            target: link.target,
                            wiki: link.wiki,
                        },
                        location: Location::Text {
                            line: link.line + 1,
                            range: link.range,
                        },
                        excerpt: excerpt(line, emphasis),
                    }
                })
                .collect();
            ParsedSource {
                format: SourceFormat::Markdown,
                links,
                headings: scan.headings,
                columns: Vec::new(),
            }
        }
        SourceFormat::Csv => {
            let parsed = csv::parse(text, csv::infer_delimiter(path, text));
            let header = csv::infer_header(&parsed.rows);
            ParsedSource {
                format: SourceFormat::Csv,
                links: csv_links(&parsed.rows, header),
                headings: Vec::new(),
                columns: if header {
                    parsed.rows[0].clone()
                } else {
                    Vec::new()
                },
            }
        }
    })
}

/// Cells whose whole value is a workspace reference, numbered as the row
/// anchors number records.
fn csv_links(rows: &[Vec<String>], header: bool) -> Vec<SourceLink> {
    let mut links = Vec::new();
    for (record, cells) in rows.iter().enumerate() {
        // The header record has no row anchor.
        let Some(row) = (record + 1)
            .checked_sub(usize::from(header))
            .filter(|r| *r > 0)
        else {
            continue;
        };
        for (column, value) in cells.iter().enumerate() {
            if !matches!(
                super::parse_intent(value),
                Some(super::Intent::Workspace { .. })
            ) {
                continue;
            }
            let mut joined = String::new();
            let mut emphasis = 0..0;
            for (c, cell) in cells.iter().enumerate() {
                if c > 0 {
                    joined.push_str(" · ");
                }
                let start = joined.len();
                joined.push_str(cell.trim());
                if c == column {
                    emphasis = start..joined.len();
                }
            }
            links.push(SourceLink {
                written: Written::Cell(value.clone()),
                location: Location::Cell {
                    row,
                    column: column + 1,
                },
                excerpt: excerpt(&joined, emphasis),
            });
        }
    }
    links
}

/// `line` cut to [`EXCERPT_CHARS`] around `emphasis`, on one line.
fn excerpt(line: &str, emphasis: Range<usize>) -> Excerpt {
    let flat: String = line
        .chars()
        .map(|c| if c.is_ascii_control() { ' ' } else { c })
        .collect();
    // An ASCII control character is one byte, as is the space replacing it.
    let line = flat.as_str();
    let emphasis = emphasis.start.min(line.len())..emphasis.end.min(line.len());
    let lead = line.len() - line.trim_start().len();
    let (mut start, mut end) = (
        lead.min(emphasis.start),
        line.trim_end().len().max(emphasis.end),
    );
    let chars_before = line[start..emphasis.start].chars().count();
    if chars_before > EXCERPT_LEAD && line[start..end].chars().count() > EXCERPT_CHARS {
        let skip = chars_before - EXCERPT_LEAD;
        start = line[start..]
            .char_indices()
            .nth(skip)
            .map_or(emphasis.start, |(i, _)| start + i);
    }
    let prefix = if start > lead { "…" } else { "" };
    let budget = EXCERPT_CHARS - prefix.chars().count();
    let mut suffix = "";
    if let Some((i, _)) = line[start..end].char_indices().nth(budget) {
        end = start + i;
        suffix = "…";
    }
    let text = format!("{prefix}{}{suffix}", &line[start..end]);
    let shift = |at: usize| at.clamp(start, end) - start + prefix.len();
    Excerpt {
        emphasis: shift(emphasis.start)..shift(emphasis.end),
        text,
    }
}

/// The hash a cached parse keeps of its content.
pub fn content_hash(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// A source's parse from `text`, reusing `previous`'s when the content is
/// the same.
pub fn cached_source(
    path: &str,
    text: &str,
    stamp: FileStamp,
    previous: Option<&CachedSource>,
) -> Option<CachedSource> {
    let hash = content_hash(text);
    if let Some(previous) = previous.filter(|p| p.hash == hash) {
        return Some(CachedSource {
            stamp,
            hash,
            parsed: previous.parsed.clone(),
        });
    }
    Some(CachedSource {
        stamp,
        hash,
        parsed: Arc::new(parse_source(path, text)?),
    })
}

/// The parse results for `files`' sources: `previous`'s where the listing
/// stamp is unchanged (and the path is not in `stale`), the rest read
/// through `read` and parsed. Returns the results and whether the sources
/// were cut short (the listing was, or there were more than
/// [`MAX_SOURCES`]); `None` when `cancelled`.
pub fn refresh(
    previous: &SourceCache,
    files: &WorkspaceFiles,
    stale: &HashSet<String>,
    mut read: impl FnMut(&str) -> Option<String>,
    cancelled: impl Fn() -> bool,
) -> Option<(SourceCache, bool)> {
    let mut next = SourceCache::new();
    let mut truncated = files.truncated();
    // A file moved or renamed keeps its size and modification time: its
    // parse moves with it, unread.
    let moved: HashMap<FileStamp, &CachedSource> = previous
        .iter()
        .filter(|(path, cached)| cached.stamp.known() && !files.contains(path))
        .map(|(_, cached)| (cached.stamp, cached))
        .collect();
    for document in files.documents() {
        if SourceFormat::of(&document.path).is_none() {
            continue;
        }
        let stamp = files.stamp(&document.path);
        if stamp.size.is_some_and(|size| size > MAX_SOURCE_BYTES) {
            continue;
        }
        if next.len() == MAX_SOURCES {
            truncated = true;
            break;
        }
        if cancelled() {
            return None;
        }
        let cached = previous.get(&document.path);
        let unchanged = cached.filter(|c| c.stamp == stamp).or_else(|| {
            cached
                .is_none()
                .then(|| moved.get(&stamp).copied())
                .flatten()
                .filter(|c| SourceFormat::of(&document.path) == Some(c.parsed.format))
        });
        if let Some(cached) = unchanged
            && stamp.known()
            && !stale.contains(&document.path)
        {
            next.insert(document.path.clone(), cached.clone());
            continue;
        }
        let Some(text) = read(&document.path) else {
            continue;
        };
        if text.len() as u64 > MAX_SOURCE_BYTES {
            continue;
        }
        if let Some(source) = cached_source(&document.path, &text, stamp, cached) {
            next.insert(document.path.clone(), source);
        }
    }
    Some((next, truncated))
}

impl BacklinkIndex {
    /// Resolve every source's links against `index` (no reading): what a
    /// listing change (a rename, a new or deleted file) costs.
    pub fn resolve(
        sources: Arc<SourceCache>,
        index: &Arc<ReferenceIndex>,
        truncated: bool,
    ) -> Self {
        let mut paths: Vec<&String> = sources.keys().collect();
        paths.sort_unstable_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
        let mut by_target: HashMap<String, Vec<Backlink>> = HashMap::new();
        for path in paths {
            let context = ReferenceContext {
                source: path.clone(),
                index: index.clone(),
            };
            for link in &sources[path].parsed.links {
                let Some((target, fragment)) = destination(&context, &link.written) else {
                    continue;
                };
                // A document's links to itself are not backlinks.
                if target == *path {
                    continue;
                }
                by_target.entry(target).or_default().push(Backlink {
                    source: path.clone(),
                    location: link.location.clone(),
                    excerpt: link.excerpt.clone(),
                    fragment,
                });
            }
        }
        Self {
            by_target,
            sources,
            truncated,
        }
    }

    /// The documents that link to `path`, grouped by source (sources in
    /// path order, each source's links in document order).
    pub fn backlinks(&self, path: &str) -> &[Backlink] {
        self.by_target.get(path).map_or(&[], Vec::as_slice)
    }

    /// Whether some sources were not read (the listing was cut short, or
    /// there were more than [`MAX_SOURCES`]): a document may have more
    /// backlinks than the index knows.
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// The parse results the index was built from (what the next build
    /// reuses).
    pub fn sources(&self) -> &Arc<SourceCache> {
        &self.sources
    }

    /// A Markdown document's heading outline, as last read (`[[` heading
    /// completion).
    pub fn headings(&self, path: &str) -> Option<&[OutlineHeading]> {
        self.sources
            .get(path)
            .filter(|s| s.parsed.format == SourceFormat::Markdown)
            .map(|s| s.parsed.headings.as_slice())
    }

    /// A table's columns as the anchors that name them on its first record
    /// (`row=1&col=Price`), as last read: `None` for a table without a
    /// header record. A header name shared by two columns is named by its
    /// number.
    pub fn column_anchors(&self, path: &str) -> Option<Vec<ColumnAnchor>> {
        let source = self
            .sources
            .get(path)
            .filter(|s| s.parsed.format == SourceFormat::Csv && !s.parsed.columns.is_empty())?;
        let columns = &source.parsed.columns;
        let lower: Vec<String> = columns.iter().map(|c| c.trim().to_lowercase()).collect();
        Some(
            columns
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let unique = lower.iter().filter(|l| **l == lower[i]).count() == 1;
                    ColumnAnchor {
                        name: name.trim().to_owned(),
                        fragment: anchor::fragment(
                            1,
                            Some((i + 1, unique.then_some(name.as_str()))),
                        ),
                    }
                })
                .collect(),
        )
    }
}

/// A table column a link can name (`[[data.csv#row=1&col=Price]]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnAnchor {
    /// The header cell, trimmed.
    pub name: String,
    /// The fragment naming the column on the first record.
    pub fragment: String,
}

/// The document a link opens, as navigation resolves it, and the fragment
/// it names. Only targets that exist.
fn destination(context: &ReferenceContext, written: &Written) -> Option<(String, Option<String>)> {
    match written {
        Written::Markdown { target, wiki } => {
            let (resolution, fragment) = markdown::workspace_destination(context, target, *wiki)?;
            Some((resolution.path.filter(|_| resolution.exists)?, fragment))
        }
        Written::Cell(value) => {
            // The resolver navigation takes is `'static`.
            let context = context.clone();
            let resolver = move |target: &str| Some(context.resolve(target));
            match super::resolve(value, Some(&resolver))? {
                Reference::Workspace {
                    status: super::Status::Resolved | super::Status::Ambiguous,
                    path: Some(path),
                    fragment,
                    ..
                } => Some((path, fragment)),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::file_bench::{
        engines::view::extension::LinkAction,
        navigation::{Document, Resolution},
        viewers::markdown::core::links::interaction::resolve_link_action,
    };
    use std::cell::RefCell;

    fn documents(paths: &[&str]) -> Vec<Document> {
        paths
            .iter()
            .map(|path| Document {
                path: (*path).into(),
                name: path.rsplit('/').next().unwrap().into(),
            })
            .collect()
    }

    /// A listing of `files` (path, stamp) and a reader over their text.
    struct Fixture {
        files: Vec<(String, i64, String)>,
        reads: RefCell<Vec<String>>,
    }

    impl Fixture {
        fn new(files: &[(&str, &str)]) -> Self {
            Self {
                // Distinct modification times, as real files have.
                files: files
                    .iter()
                    .enumerate()
                    .map(|(i, (p, t))| ((*p).into(), 100 * (i as i64 + 1), (*t).into()))
                    .collect(),
                reads: RefCell::default(),
            }
        }
        fn listing(&self) -> WorkspaceFiles {
            let paths: Vec<&str> = self.files.iter().map(|(p, ..)| p.as_str()).collect();
            WorkspaceFiles::new(documents(&paths), false).with_stamps(
                self.files
                    .iter()
                    .map(|(p, stamp, text)| {
                        (
                            p.clone(),
                            FileStamp {
                                size: Some(text.len() as u64),
                                modified_ms: Some(*stamp),
                            },
                        )
                    })
                    .collect(),
            )
        }
        fn write(&mut self, path: &str, text: &str) {
            let file = self.files.iter_mut().find(|(p, ..)| p == path).unwrap();
            file.1 += 1;
            file.2 = text.into();
        }
        fn rename(&mut self, from: &str, to: &str) {
            self.files.iter_mut().find(|(p, ..)| p == from).unwrap().0 = to.into();
        }
        fn refresh(&self, previous: &SourceCache) -> (BacklinkIndex, WorkspaceFiles) {
            let files = self.listing();
            let (sources, truncated) = refresh(
                previous,
                &files,
                &HashSet::new(),
                |path| {
                    self.reads.borrow_mut().push(path.into());
                    self.files
                        .iter()
                        .find(|(p, ..)| p == path)
                        .map(|(.., t)| t.clone())
                },
                || false,
            )
            .unwrap();
            let index = BacklinkIndex::resolve(Arc::new(sources), files.index(), truncated);
            (index, files)
        }
        fn take_reads(&self) -> Vec<String> {
            let mut reads = std::mem::take(&mut *self.reads.borrow_mut());
            reads.sort();
            reads
        }
    }

    fn summary(index: &BacklinkIndex, target: &str) -> Vec<(String, Location, Option<String>)> {
        index
            .backlinks(target)
            .iter()
            .map(|b| (b.source.clone(), b.location.clone(), b.fragment.clone()))
            .collect()
    }

    fn line(n: usize, text: &str, needle: &str) -> Location {
        let start = text.find(needle).unwrap();
        Location::Text {
            line: n,
            range: start..start + needle.len(),
        }
    }

    /// Wiki, inline and reference links count; links in code fences,
    /// inline code and images do not, nor do external URLs.
    #[test]
    fn markdown_wiki_inline_and_reference_links_outside_code_are_extracted() {
        let source = "# Notes\n\
See [[Spec]] and [the plan](plan.md#Next%20Steps).\n\
A [reference][r] link, `[[Spec]]` in code, ![img](plan.md).\n\
```\n[[Spec]] [x](plan.md)\n```\n\
<https://example.com> [[Spec#Goals|goals]]\n\n\
[r]: ./plan.md\n";
        let fixture = Fixture::new(&[
            ("notes/a.md", source),
            ("notes/Spec.md", "# Goals\n"),
            ("notes/plan.md", "# Next Steps\n"),
        ]);
        let (index, _) = fixture.refresh(&SourceCache::new());
        assert_eq!(
            summary(&index, "notes/Spec.md"),
            [
                ("notes/a.md".into(), line(2, source, "[[Spec]]"), None),
                (
                    "notes/a.md".into(),
                    line(7, source, "[[Spec#Goals|goals]]"),
                    Some("Goals".into())
                ),
            ]
        );
        assert_eq!(
            summary(&index, "notes/plan.md"),
            [
                (
                    "notes/a.md".into(),
                    line(2, source, "[the plan](plan.md#Next%20Steps)"),
                    Some("Next Steps".into())
                ),
                ("notes/a.md".into(), line(3, source, "[reference][r]"), None),
            ]
        );
        // The excerpt is the line, the link emphasized.
        let first = &index.backlinks("notes/Spec.md")[0].excerpt;
        assert_eq!(
            first.text,
            "See [[Spec]] and [the plan](plan.md#Next%20Steps)."
        );
        assert_eq!(&first.text[first.emphasis.clone()], "[[Spec]]");
        // The outline is kept for `[[` completion.
        assert_eq!(
            index
                .headings("notes/plan.md")
                .unwrap()
                .iter()
                .map(|h| (h.level, h.text.as_str()))
                .collect::<Vec<_>>(),
            [(1, "Next Steps")]
        );
    }

    /// Cells whose whole value is a reference, numbered as the row anchors
    /// number records (below the header), with the record as the excerpt.
    #[test]
    fn csv_reference_cells_are_extracted_with_row_anchor_locations() {
        let table = "Name,Spec,Note,Count\n\
Alpha,[[Spec]],plain text,1\n\
Beta,see [[Spec]],./notes/plan.md#Next Steps,2\n\
Gamma,[Plan](notes/plan.md),https://example.com,3\n";
        let fixture = Fixture::new(&[
            ("data.csv", table),
            ("notes/Spec.md", ""),
            ("notes/plan.md", ""),
        ]);
        let (index, _) = fixture.refresh(&SourceCache::new());
        let cell = |row, column| Location::Cell { row, column };
        assert_eq!(
            summary(&index, "notes/Spec.md"),
            [("data.csv".into(), cell(1, 2), None)]
        );
        assert_eq!(
            summary(&index, "notes/plan.md"),
            [
                ("data.csv".into(), cell(2, 3), Some("Next Steps".into())),
                ("data.csv".into(), cell(3, 2), None),
            ]
        );
        let backlink = &index.backlinks("notes/Spec.md")[0];
        assert_eq!(backlink.excerpt.text, "Alpha · [[Spec]] · plain text · 1");
        assert_eq!(
            &backlink.excerpt.text[backlink.excerpt.emphasis.clone()],
            "[[Spec]]"
        );
        assert_eq!(backlink.location.anchor().as_deref(), Some("row=1&col=2"));
        // A table without a header counts from its first record.
        let fixture = Fixture::new(&[("list.csv", "[[Spec]]\n[[Spec]]\n"), ("Spec.md", "")]);
        let (index, _) = fixture.refresh(&SourceCache::new());
        assert_eq!(
            summary(&index, "Spec.md"),
            [
                ("list.csv".into(), cell(1, 1), None),
                ("list.csv".into(), cell(2, 1), None)
            ]
        );
    }

    /// Every backlink names the document the link's click opens: the
    /// nearest of several with the same name, nothing for a missing
    /// target, and never the source itself.
    #[test]
    fn resolution_agrees_with_navigation_for_ambiguous_and_missing_targets() {
        let source = "[[Spec]] [s](../Spec.md) [[Nowhere]] [x](missing.md) [[a]] [[#Top]]\n";
        let fixture = Fixture::new(&[
            ("b/c/a.md", source),
            ("a/Spec.md", ""),
            ("b/Spec.md", ""),
            ("b/c/Spec.md", ""),
            ("t.csv", "Link\n[[Spec]]\n[[Nowhere]]\n"),
        ]);
        let (index, files) = fixture.refresh(&SourceCache::new());
        // Navigation's own answer for each link of the Markdown source.
        let context = ReferenceContext {
            source: "b/c/a.md".into(),
            index: files.index().clone(),
        };
        let opens = |target: &str, wiki: bool| match resolve_link_action(
            Some(&context),
            target,
            wiki,
            |_| None,
        ) {
            Some(LinkAction::Workspace(paths) | LinkAction::WorkspaceAt { paths, .. }) => {
                paths.first().cloned()
            }
            _ => None,
        };
        assert_eq!(opens("Spec", true).as_deref(), Some("b/c/Spec.md"));
        assert_eq!(opens("../Spec.md", false).as_deref(), Some("b/Spec.md"));
        assert_eq!(opens("Nowhere", true), None);
        assert_eq!(opens("missing.md", false), None);
        let mut targets: Vec<(&str, &str)> = ["a/Spec.md", "b/Spec.md", "b/c/Spec.md", "b/c/a.md"]
            .into_iter()
            .flat_map(|target| {
                index
                    .backlinks(target)
                    .iter()
                    .map(move |b| (b.source.as_str(), target))
            })
            .collect();
        targets.sort();
        assert_eq!(
            targets,
            [
                ("b/c/a.md", "b/Spec.md"),
                ("b/c/a.md", "b/c/Spec.md"),
                // The cell's nearest `Spec` from the root is the first in
                // path order, as its click opens.
                ("t.csv", "a/Spec.md"),
            ]
        );
        let cell = super::super::resolve(
            "[[Spec]]",
            Some(&{
                let context = ReferenceContext {
                    source: "t.csv".into(),
                    index: files.index().clone(),
                };
                move |t: &str| Some(context.resolve(t))
            }),
        );
        assert!(matches!(
            cell,
            Some(Reference::Workspace { path: Some(p), .. }) if p == "a/Spec.md"
        ));
        assert!(index.backlinks("Nowhere").is_empty());
        assert!(index.backlinks("missing.md").is_empty());
        assert!(!index.truncated());
    }

    /// A new listing reads only what changed; a save replaces one source;
    /// a renamed target takes its backlinks along without reading anything.
    #[test]
    fn updates_reread_only_changed_sources_and_renames_only_re_resolve() {
        let mut fixture = Fixture::new(&[
            ("a.md", "[[Spec]]\n"),
            ("b.md", "nothing\n"),
            ("docs/Spec.md", "# Spec\n"),
        ]);
        let (index, _) = fixture.refresh(&SourceCache::new());
        assert_eq!(fixture.take_reads(), ["a.md", "b.md", "docs/Spec.md"]);
        assert_eq!(summary(&index, "docs/Spec.md").len(), 1);

        // Unchanged: nothing is read again.
        let (index, _) = fixture.refresh(index.sources());
        assert!(fixture.take_reads().is_empty());

        // `b.md` is saved with a link: only it is read.
        fixture.write("b.md", "intro\nsee [[Spec]]\n");
        let (index, _) = fixture.refresh(index.sources());
        assert_eq!(fixture.take_reads(), ["b.md"]);
        assert_eq!(
            summary(&index, "docs/Spec.md")
                .into_iter()
                .map(|(s, l, _)| (s, l))
                .collect::<Vec<_>>(),
            [
                ("a.md".into(), line(1, "[[Spec]]\n", "[[Spec]]")),
                (
                    "b.md".into(),
                    Location::Text {
                        line: 2,
                        range: 10..18
                    }
                ),
            ]
        );

        // The target moves: its backlinks follow, and nothing is read (the
        // moved file's parse moves with its stamp).
        fixture.rename("docs/Spec.md", "archive/Spec.md");
        let (index, _) = fixture.refresh(index.sources());
        assert!(fixture.take_reads().is_empty());
        assert!(index.backlinks("docs/Spec.md").is_empty());
        assert_eq!(summary(&index, "archive/Spec.md").len(), 2);

        // Renamed to another name: `[[Spec]]` now names nothing.
        fixture.rename("archive/Spec.md", "archive/Plan.md");
        let (index, _) = fixture.refresh(index.sources());
        assert!(fixture.take_reads().is_empty());
        assert!(index.backlinks("archive/Plan.md").is_empty());

        // A save's text replaces the source's parse directly.
        let mut sources = (**index.sources()).clone();
        let saved = cached_source(
            "a.md",
            "[[Plan]]\n",
            FileStamp::default(),
            sources.get("a.md"),
        )
        .unwrap();
        sources.insert("a.md".into(), saved);
        let files = fixture.listing();
        let index = BacklinkIndex::resolve(Arc::new(sources), files.index(), false);
        assert_eq!(summary(&index, "archive/Plan.md").len(), 1);
        // Its stamp is unknown, so the next listing reads it once more.
        let (_, _) = fixture.refresh(index.sources());
        assert_eq!(fixture.take_reads(), ["a.md"]);
    }

    #[test]
    fn sources_are_bounded_by_size_and_count() {
        let mut files: Vec<(String, String)> = (0..MAX_SOURCES + 3)
            .map(|i| (format!("n{i}.csv"), "[[Spec]]".to_owned()))
            .collect();
        files.push(("big.md".into(), "[[Spec]]".into()));
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        let mut stamps: HashMap<String, FileStamp> = HashMap::new();
        stamps.insert(
            "big.md".into(),
            FileStamp {
                size: Some(MAX_SOURCE_BYTES + 1),
                modified_ms: Some(1),
            },
        );
        let listing = WorkspaceFiles::new(documents(&paths), false).with_stamps(stamps);
        let reads = RefCell::new(0usize);
        let (sources, truncated) = refresh(
            &SourceCache::new(),
            &listing,
            &HashSet::new(),
            |_| {
                *reads.borrow_mut() += 1;
                Some("x".into())
            },
            || false,
        )
        .unwrap();
        assert!(truncated);
        assert_eq!(sources.len(), MAX_SOURCES);
        assert_eq!(*reads.borrow(), MAX_SOURCES);
        assert!(!sources.contains_key("big.md"));
        // A cancelled refresh yields nothing.
        assert!(
            refresh(
                &SourceCache::new(),
                &listing,
                &HashSet::new(),
                |_| None,
                || true
            )
            .is_none()
        );
        // A listing that was cut short leaves the index truncated too.
        let listing = WorkspaceFiles::new(documents(&["a.md"]), true);
        let (_, truncated) = refresh(
            &SourceCache::new(),
            &listing,
            &HashSet::new(),
            |_| None,
            || false,
        )
        .unwrap();
        assert!(truncated);
        let _ = Resolution::default();
    }

    #[test]
    fn long_lines_are_cut_around_the_link() {
        let long = format!("{} [[Spec]] {}", "a".repeat(300), "b".repeat(300));
        let start = long.find("[[").unwrap();
        let cut = excerpt(&long, start..start + 8);
        assert_eq!(cut.text.chars().count(), EXCERPT_CHARS + 1);
        assert!(cut.text.starts_with('…') && cut.text.ends_with('…'));
        assert_eq!(&cut.text[cut.emphasis.clone()], "[[Spec]]");
        assert_eq!(
            cut.text[..cut.emphasis.start].chars().count(),
            EXCERPT_LEAD + 1
        );
        // Short lines stay whole, their indentation and tabs dropped.
        let short = excerpt("\t  - see [[Spec]]\t", 9..17);
        assert_eq!(short.text, "- see [[Spec]]");
        assert_eq!(&short.text[short.emphasis.clone()], "[[Spec]]");
    }
}
