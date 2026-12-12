//! The Themes Folder (`<data dir>/themes`): one theme family per `.json`
//! file in po-theme's format (`assets/themes/README.md`), or a directory
//! holding one as `theme.json`. The folder also holds the format's JSON
//! Schema (`theme.schema.json`), kept current so an editor checks and
//! completes theme files offline, and the README.
//!
//! CSS themes from earlier versions are converted once: `legacy` reads one
//! with the old reader and turns it into a family, the family is written
//! next to it as `<name>.json` and the CSS moves to `css-backup/`. The
//! conversion goes away one release after JSON themes ship.
use super::legacy::{self, reader};
use po_theme::file::{self as theme_file, Family};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The JSON Schema every theme file can point at (`"$schema"`).
pub const SCHEMA_FILE: &str = "theme.schema.json";
/// Where converted CSS themes are kept.
pub const CSS_BACKUP: &str = "css-backup";
/// The guide, copied into the folder once per version of it.
pub const GUIDE: &str = include_str!("../../../../../assets/themes/README.md");
const README: &str = "README.md";
const GUIDE_MARKER: &str = ".puppyone-theme-guide-v2";
/// How the guide of earlier versions (CSS themes) begins.
const OLD_GUIDE_TITLE: &str = "# PuppyOne Sub Themes";
/// The TS app's own compatibility folder: never a theme.
const LEGACY_CUSTOM_DIRECTORY: &str = "puppyone-custom-css";
/// The id the TS app gave that folder's CSS; a preference holding it is reset.
pub const LEGACY_CUSTOM_THEME_ID: &str = "local.puppyone.custom-css";
const STARTER: &str = "custom-theme";
const PACKAGE_FILE: &str = "theme.json";
const MAX_ENTRIES: usize = 200;
const MAX_THEME_BYTES: u64 = 1024 * 1024;

/// One folder change at a time: the guide, the next free name.
static QUEUE: Mutex<()> = Mutex::new(());

/// An installed family and the file it came from (relative to the folder).
#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub family: Family,
    pub file: String,
}

/// Something Settings shows about one entry of the folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    /// The entry: `peach.json`, `paper/theme.json`, `old.css`.
    pub source: String,
    pub message: Message,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// A problem inside a theme file; the rest of the file still counts.
    Theme(theme_file::Diagnostic),
    /// The file could not be read (too large, not text, I/O).
    Unreadable(String),
    /// Another file already has this id; this one is ignored.
    DuplicateId(String),
    /// A built-in theme has this id; this file is ignored.
    BuiltinId(String),
    /// Not a problem: a CSS theme became this file; the CSS is in `css-backup/`.
    Converted(String),
    /// A CSS theme the old reader could not read; left where it is.
    NotConverted(String),
    /// A CSS theme whose `.json` name is taken; left where it is.
    NameTaken(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub installed: Vec<Installed>,
    pub diagnostics: Vec<Diagnostic>,
}

/// What the `+` action wrote.
#[derive(Clone, Debug, PartialEq)]
pub struct Created {
    pub id: String,
    pub path: PathBuf,
}

pub struct Folder {
    root: PathBuf,
}

impl Folder {
    /// The folder of the data directory `data_dir`.
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            root: data_dir.join("themes"),
        }
    }

    pub fn directory(&self) -> PathBuf {
        self.root.clone()
    }

    /// Create the folder (inside the data directory, never a link out of
    /// it), copy this version's guide in once and keep the schema current.
    /// A README of the user's own is left alone; the guide of earlier
    /// versions is replaced.
    pub fn ensure_root(&self) -> Result<PathBuf, String> {
        let message = |e: io::Error| e.to_string();
        let data_dir = self.root.parent().unwrap_or(&self.root);
        std::fs::create_dir_all(&self.root).map_err(message)?;
        let data = std::fs::canonicalize(data_dir).map_err(message)?;
        let root = std::fs::canonicalize(&self.root).map_err(message)?;
        if root != data.join("themes") {
            return Err("The themes folder must stay inside the app's data folder.".into());
        }
        let message = |e: io::Error| sanitize(&e.to_string(), &root);
        let _queue = QUEUE.lock().unwrap_or_else(|p| p.into_inner());
        if std::fs::symlink_metadata(root.join(GUIDE_MARKER)).is_err() {
            let ours = match std::fs::read_to_string(root.join(README)) {
                Ok(text) => text.starts_with(OLD_GUIDE_TITLE),
                Err(e) => e.kind() == io::ErrorKind::NotFound,
            };
            if ours {
                write_atomic(&root, README, GUIDE).map_err(message)?;
            }
            write_atomic(&root, GUIDE_MARKER, "2\n").map_err(message)?;
        }
        let schema = schema_text();
        if std::fs::read_to_string(root.join(SCHEMA_FILE)).ok().as_deref() != Some(&schema) {
            write_atomic(&root, SCHEMA_FILE, &schema).map_err(message)?;
        }
        Ok(root)
    }

    /// Every theme file, after converting CSS themes; what could not be
    /// read or was ignored comes back as diagnostics, in folder order.
    pub fn list(&self) -> Result<Snapshot, String> {
        let root = self.ensure_root()?;
        let mut snapshot = Snapshot::default();
        convert_css(&root, &mut snapshot.diagnostics);
        for (name, is_dir) in entries(&root)? {
            let file = if is_dir {
                let path = root.join(&name).join(PACKAGE_FILE);
                if !path.is_file() || !is_theme_file(&path) {
                    continue;
                }
                format!("{name}/{PACKAGE_FILE}")
            } else if name.to_lowercase().ends_with(".json") && name != SCHEMA_FILE {
                name
            } else {
                continue;
            };
            let mut report = |message: Message| {
                snapshot.diagnostics.push(Diagnostic {
                    source: file.clone(),
                    message,
                })
            };
            let text = match read(&root.join(&file)) {
                Ok(text) => text,
                Err(e) => {
                    report(Message::Unreadable(sanitize(&e, &root)));
                    continue;
                }
            };
            let family = match theme_file::parse(&text) {
                Ok((family, problems)) => {
                    problems.into_iter().for_each(|p| report(Message::Theme(p)));
                    family
                }
                Err(problem) => {
                    report(Message::Theme(problem));
                    continue;
                }
            };
            if po_theme::Registry::builtin().family(&family.id).is_some() {
                report(Message::BuiltinId(family.id));
            } else if snapshot.installed.iter().any(|i| i.family.id == family.id) {
                report(Message::DuplicateId(family.id));
            } else {
                snapshot.installed.push(Installed { family, file });
            }
        }
        Ok(snapshot)
    }

    /// The `+` action: the first free `custom-theme[-n].json`.
    pub fn create(&self) -> Result<Created, String> {
        let root = self.ensure_root()?;
        let _queue = QUEUE.lock().unwrap_or_else(|p| p.into_inner());
        for index in 1..=MAX_ENTRIES {
            let stem = match index {
                1 => STARTER.to_owned(),
                n => format!("{STARTER}-{n}"),
            };
            let path = root.join(format!("{stem}.json"));
            if root.join(&stem).exists() {
                continue;
            }
            let id = format!("user.{stem}");
            let name = match index {
                1 => "Custom Theme".to_owned(),
                n => format!("Custom Theme {n}"),
            };
            let written = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut file| {
                    io::Write::write_all(&mut file, starter(&id, &name).as_bytes())
                });
            match written {
                Ok(()) => return Ok(Created { id, path }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(sanitize(&e.to_string(), &root)),
            }
        }
        Err("The themes folder has reached its limit.".into())
    }
}

/// The schema as the folder keeps it.
pub fn schema_text() -> String {
    serde_json::to_string_pretty(&po_theme::export::schema()).unwrap_or_default() + "\n"
}

/// A new theme: both appearances on Neutral, with a few keys to start from.
pub fn starter(id: &str, name: &str) -> String {
    let theme = |appearance: &str, canvas: &str, accent: &str| {
        serde_json::json!({
            "appearance": appearance,
            "inherits": po_theme::NEUTRAL,
            "style": { "canvas": canvas, "accent": accent },
            "markdown": { "link.color": accent },
        })
    };
    let family = serde_json::json!({
        "$schema": format!("./{SCHEMA_FILE}"),
        "id": id,
        "name": name,
        "themes": [
            theme("light", "#fafafa", "#2563eb"),
            theme("dark", "#161616", "#60a5fa"),
        ],
    });
    serde_json::to_string_pretty(&family).unwrap_or_default() + "\n"
}

/// The folder's entries in display order: no links, no hidden files.
fn entries(root: &Path) -> Result<Vec<(String, bool)>, String> {
    let mut entries: Vec<(String, bool)> = std::fs::read_dir(root)
        .map_err(|e| sanitize(&e.to_string(), root))?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let kind = e.file_type().ok()?;
            let name = e.file_name().to_string_lossy().into_owned();
            (!kind.is_symlink() && !name.starts_with('.')).then_some((name, kind.is_dir()))
        })
        .filter(|(name, is_dir)| {
            !(*is_dir && (name == CSS_BACKUP || name == LEGACY_CUSTOM_DIRECTORY))
        })
        .collect();
    entries.sort_by(|a, b| locale_compare(&a.0, &b.0));
    entries.truncate(MAX_ENTRIES);
    Ok(entries)
}

fn read(path: &Path) -> Result<String, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_THEME_BYTES {
        return Err(format!("larger than {} KB", MAX_THEME_BYTES / 1024));
    }
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

/// Whether `path` is a theme file (it has `themes`), not the manifest of
/// a CSS package.
fn is_theme_file(path: &Path) -> bool {
    read(path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .is_some_and(|json| json.get("themes").is_some())
}

/// Whether entry `name` is a CSS theme of an earlier version.
fn is_css_theme(root: &Path, name: &str, is_dir: bool) -> bool {
    if !is_dir {
        return name.to_lowercase().ends_with(".css");
    }
    let package = root.join(name);
    package.join("theme.css").is_file()
        || (package.join(PACKAGE_FILE).is_file() && !is_theme_file(&package.join(PACKAGE_FILE)))
}

/// Convert every CSS theme: write `<name>.json`, move the CSS to
/// `css-backup/`. One that cannot be converted stays and is reported.
fn convert_css(root: &Path, out: &mut Vec<Diagnostic>) {
    let Ok(entries) = entries(root) else {
        return;
    };
    for (name, is_dir) in entries {
        if !is_css_theme(root, &name, is_dir) {
            continue;
        }
        let mut report = |message: Message| {
            out.push(Diagnostic {
                source: name.clone(),
                message,
            })
        };
        let stem = if is_dir {
            name.clone()
        } else {
            name[..name.len() - ".css".len()].to_owned()
        };
        let target = format!("{stem}.json");
        if std::fs::symlink_metadata(root.join(&target)).is_ok() {
            report(Message::NameTaken(target));
            continue;
        }
        let theme = match reader::load_entry(root, &name, is_dir) {
            Ok(Some(theme)) => theme,
            Ok(None) => continue,
            Err(e) => {
                report(Message::NotConverted(sanitize(&e, root)));
                continue;
            }
        };
        let family = legacy::family(&theme);
        let text = serde_json::to_string_pretty(&po_theme::export::family(
            &family,
            &format!("./{SCHEMA_FILE}"),
        ))
        .unwrap_or_default()
            + "\n";
        let written = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(root.join(&target))
            .and_then(|mut file| io::Write::write_all(&mut file, text.as_bytes()));
        if let Err(e) = written {
            report(Message::NotConverted(sanitize(&e.to_string(), root)));
            continue;
        }
        if let Err(e) = keep(root, &name) {
            // Without the move the CSS would convert again: undo.
            let _ = std::fs::remove_file(root.join(&target));
            report(Message::NotConverted(sanitize(&e.to_string(), root)));
            continue;
        }
        report(Message::Converted(target));
    }
}

/// Move entry `name` into `css-backup/`, under a free name.
fn keep(root: &Path, name: &str) -> io::Result<()> {
    let backup = root.join(CSS_BACKUP);
    std::fs::create_dir_all(&backup)?;
    let mut destination = backup.join(name);
    let mut n = 2;
    while std::fs::symlink_metadata(&destination).is_ok() {
        destination = backup.join(format!("{name}-{n}"));
        n += 1;
    }
    std::fs::rename(root.join(name), destination)
}


/// Write `name` in `directory` through a temporary file.
fn write_atomic(directory: &Path, name: &str, content: &str) -> io::Result<()> {
    let temp = directory.join(format!(
        ".{name}.{}-{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .and_then(|mut file| io::Write::write_all(&mut file, content.as_bytes()))
        .and_then(|()| std::fs::rename(&temp, directory.join(name)));
    let _ = std::fs::remove_file(&temp);
    result
}

/// `message` without the folder's own path (`<themes>` instead), at most
/// 500 UTF-16 units, as Settings shows it.
pub(crate) fn sanitize(message: &str, root: &Path) -> String {
    let mut replaced = message.replace(&root.display().to_string(), "<themes>");
    if replaced.contains("<themes>\\") {
        replaced = replaced.replace('\\', "/");
    }
    let units: Vec<u16> = replaced.encode_utf16().take(500).collect();
    String::from_utf16_lossy(&units)
}

/// `String.prototype.localeCompare` (ICU root collation) for file names:
/// spaces, then punctuation in ICU order, digits, then letters ignoring
/// case and accents; accents, then case (lower first) break ties.
pub(crate) fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
    const PUNCTUATION: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    let key = |s: &str| {
        let mut primary = Vec::new();
        let mut secondary = Vec::new();
        let mut tertiary = Vec::new();
        for c in s.nfd() {
            if is_combining_mark(c) {
                if let Some(last) = secondary.last_mut() {
                    *last = c as u32;
                }
                continue;
            }
            let weight = if c.is_whitespace() {
                (0, 0)
            } else if let Some(i) = PUNCTUATION.find(c) {
                (1, i as u32)
            } else if c.is_ascii_digit() {
                (2, c as u32)
            } else if c.is_alphabetic() {
                (3, c.to_lowercase().next().unwrap_or(c) as u32)
            } else {
                (4, c as u32)
            };
            primary.push(weight);
            secondary.push(0);
            tertiary.push(u8::from(c.is_uppercase()));
        }
        (primary, secondary, tertiary)
    };
    key(a).cmp(&key(b)).then_with(|| a.cmp(b))
}


#[cfg(test)]
#[path = "folder_tests.rs"]
mod integration_tests;
