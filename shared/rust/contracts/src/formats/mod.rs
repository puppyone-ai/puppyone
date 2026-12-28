//! The canonical file format registry: a port of
//! `src/shared-ui/core/fileFormats.ts` over the product's own table
//! (`assets/formats/file-formats.json`, imported by
//! `tools/import-formats.py`). Pure: no GPUI, no I/O.
//!
//! Every registry that picks behaviour by file type — editor viewers
//! (`file_bench::registry`), diff renderers, file icons — resolves the format
//! here first and then matches on its fields, never on raw extensions.
use serde::Deserialize;
pub mod markdown;
use std::{
    collections::{BTreeMap, HashMap},
    sync::OnceLock,
};

/// `FileCategory`.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Image,
    Audio,
    Video,
    App,
    Markdown,
    Text,
    Code,
    Data,
    Document,
    Archive,
    Binary,
}

/// `FileFormat`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileFormat {
    pub id: String,
    pub label: String,
    /// Explicit semantic identity for formats whose product family matters.
    #[serde(default)]
    pub semantic_kind: Option<String>,
    #[serde(default)]
    pub filenames: Vec<String>,
    #[serde(default)]
    pub filename_patterns: Vec<String>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub mime_types: Vec<String>,
    /// Preferred MIME keyed by the registered extension (with its dot).
    #[serde(default)]
    pub mime_types_by_extension: BTreeMap<String, String>,
    pub category: Category,
    /// The format's `ViewerId` (`markdown-editor`, `image-preview`, …).
    pub default_viewer: String,
    #[serde(default)]
    pub available_viewers: Vec<String>,
    pub editable: bool,
    pub ingest_strategy: String,
    #[serde(default)]
    pub monaco_language: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Table {
    formats: Vec<FileFormat>,
    unknown_format: FileFormat,
}

struct Registry {
    formats: Vec<FileFormat>,
    unknown: FileFormat,
    image_unknown: FileFormat,
    text_unknown: FileFormat,
    by_id: HashMap<String, usize>,
    by_filename: HashMap<String, usize>,
    by_extension: HashMap<String, usize>,
    by_mime: HashMap<String, usize>,
    patterns: Vec<(String, usize)>,
}

/// Maximum prefix inspected by [`sniff`] (`RG-01`).
pub const SNIFF_HEAD_BYTES: usize = 4096;

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let table: Table =
            serde_json::from_str(include_str!("../../../../../assets/formats/file-formats.json"))
                .expect("imported format registry");
        // Later entries win, like the product's `Map.set` indexes.
        let mut registry = Registry {
            by_id: HashMap::new(),
            by_filename: HashMap::new(),
            by_extension: HashMap::new(),
            by_mime: HashMap::new(),
            patterns: Vec::new(),
            image_unknown: FileFormat {
                id: "image-unknown".into(),
                label: "Image".into(),
                category: Category::Image,
                default_viewer: "image-preview".into(),
                ..table.unknown_format.clone()
            },
            text_unknown: FileFormat {
                id: "text-unknown".into(),
                label: "Text".into(),
                category: Category::Text,
                default_viewer: "plain-text".into(),
                editable: true,
                monaco_language: Some("plaintext".into()),
                ..table.unknown_format.clone()
            },
            unknown: table.unknown_format,
            formats: table.formats,
        };
        for (index, format) in registry.formats.iter().enumerate() {
            registry.by_id.insert(format.id.clone(), index);
            for name in &format.filenames {
                registry.by_filename.insert(name.to_lowercase(), index);
            }
            for pattern in &format.filename_patterns {
                registry.patterns.push((pattern.to_lowercase(), index));
            }
            for extension in &format.extensions {
                registry
                    .by_extension
                    .insert(extension.to_lowercase(), index);
            }
            for mime in &format.mime_types {
                registry.by_mime.insert(mime.to_lowercase(), index);
            }
        }
        registry
    })
}

/// Every registered format, in registry order (`FILE_FORMATS`).
pub fn all() -> &'static [FileFormat] {
    &registry().formats
}
/// `UNKNOWN_FORMAT`: an opaque binary with the placeholder viewer.
pub fn unknown() -> &'static FileFormat {
    &registry().unknown
}
/// Safe fallback text format for unrecognized UTF-8 text (`plain-text` viewer).
pub fn text_unknown() -> &'static FileFormat {
    &registry().text_unknown
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
fn normalize_mime(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_lowercase()
}

/// `resolveFileFormat`: exact filename, then the longest registered
/// extension (`.d.ts` before `.ts`), then filename patterns (directory
/// qualified, like Git rebase state), then MIME type; unknown otherwise.
pub fn resolve(name: Option<&str>, mime: Option<&str>) -> &'static FileFormat {
    let registry = registry();
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        let base = basename(name).to_lowercase();
        if let Some(&index) = registry.by_filename.get(&base) {
            return &registry.formats[index];
        }
        if let Some(format) = match_extension(&base) {
            return format;
        }
        let normalized = name.replace('\\', "/").to_lowercase();
        let base = basename(&normalized);
        for (pattern, index) in &registry.patterns {
            if glob(pattern, &normalized) || glob(pattern, base) {
                return &registry.formats[*index];
            }
        }
    }
    if let Some(mime) = mime {
        let mime = normalize_mime(mime);
        if let Some(&index) = registry.by_mime.get(&mime) {
            return &registry.formats[index];
        }
        if mime.starts_with("image/") {
            return &registry.image_unknown;
        }
        if mime.starts_with("text/")
            || mime == "application/javascript"
            || mime == "application/typescript"
        {
            return &registry.text_unknown;
        }
    }
    &registry.unknown
}
/// Shorthand for a file name without a MIME type.
pub fn of(name: &str) -> &'static FileFormat {
    resolve(Some(name), None)
}

fn format_by_id(id: &str) -> Option<&'static FileFormat> {
    let reg = registry();
    reg.by_id.get(id).map(|&index| &reg.formats[index])
}

/// Content-based format sniffing (`RG-01`) over at most [`SNIFF_HEAD_BYTES`]
/// (`4096`) leading bytes.
///
/// Security invariant (`RG-01`): sniffing NEVER selects executable content
/// viewers (`"html"`, `"puppyone-app"`).
pub fn sniff(head: &[u8]) -> Option<&'static FileFormat> {
    let slice = &head[..head.len().min(SNIFF_HEAD_BYTES)];
    if slice.is_empty() {
        return None;
    }

    let matched = if slice.starts_with(b"\x89PNG\r\n\x1a\n") {
        format_by_id("png")
    } else if slice.starts_with(b"\xff\xd8\xff") {
        format_by_id("jpeg")
    } else if slice.starts_with(b"GIF87a") || slice.starts_with(b"GIF89a") {
        format_by_id("gif")
    } else if slice.len() >= 12 && &slice[..4] == b"RIFF" && &slice[8..12] == b"WEBP" {
        format_by_id("webp")
    } else if slice.len() >= 12 && &slice[..4] == b"RIFF" && &slice[8..12] == b"WAVE" {
        format_by_id("wav")
    } else if slice.starts_with(b"%PDF-") {
        format_by_id("pdf")
    } else if slice.starts_with(b"SQLite format 3\0") {
        format_by_id("database-candidate")
    } else if slice.starts_with(b"PK\x03\x04")
        || slice.starts_with(b"PK\x05\x06")
        || slice.starts_with(b"PK\x07\x08")
    {
        format_by_id("zip")
    } else if slice.starts_with(b"\x1f\x8b") {
        format_by_id("gzip")
    } else if slice.starts_with(b"ID3")
        || (slice.len() >= 2
            && slice[0] == 0xff
            && (slice[1] & 0xe0) == 0xe0
            && (slice[1] & 0x18) != 0x08
            && (slice[1] & 0x06) != 0x00)
    {
        format_by_id("mp3")
    } else if slice.len() >= 8 && &slice[4..8] == b"ftyp" {
        format_by_id("mp4")
    } else if slice.starts_with(b"OggS") {
        format_by_id("ogg-audio")
    } else if slice.starts_with(b"\0asm") {
        format_by_id("executable")
    } else if is_sniffable_utf8_text(slice) {
        Some(text_unknown())
    } else {
        None
    };

    if let Some(format) = matched {
        debug_assert!(
            !matches!(format.id.as_str(), "html" | "puppyone-app"),
            "sniff must never return an executable viewer format"
        );
    }
    matched
}

fn is_sniffable_utf8_text(slice: &[u8]) -> bool {
    if slice.is_empty() || slice.contains(&0) {
        return false;
    }
    match std::str::from_utf8(slice) {
        Ok(_) => true,
        // Allow an incomplete 1–3 byte UTF-8 codepoint cut right at the 4096-byte boundary.
        Err(err) => err.error_len().is_none() && slice.len() == SNIFF_HEAD_BYTES,
    }
}

/// Name-first format resolution with content-sniffing fallback (`RG-01`):
/// invokes [`sniff`] ONLY when [`resolve`] returns [`unknown`], never overriding
/// a recognized filename, extension or MIME type.
pub fn resolve_with_sniff(
    name: Option<&str>,
    mime: Option<&str>,
    head: Option<&[u8]>,
) -> &'static FileFormat {
    let resolved = resolve(name, mime);
    if resolved.is_known() {
        return resolved;
    }
    head.and_then(sniff).unwrap_or(resolved)
}

/// `getMatchedExtension`: compound registered extensions (`.d.ts`) win.
pub fn matched_extension(name: &str) -> Option<String> {
    let lower = basename(name).to_lowercase();
    let last = lower.rfind('.')?;
    if let Some(second) = lower[..last].rfind('.')
        && registry().by_extension.contains_key(&lower[second..])
    {
        return Some(lower[second + 1..].to_owned());
    }
    Some(lower[last + 1..].to_owned())
}
/// `globPatternToRegExp`: `**/` → `(?:.*/)?`, `**` → `.*`, `*` → `[^/]*`,
/// `?` → `[^/]`; the whole text must match.
pub fn glob(pattern: &str, text: &str) -> bool {
    fn go(p: &[u8], t: &[u8]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some(b'*') if p.starts_with(b"**/") => {
                (0..=t.len()).any(|i| (i == 0 || t[i - 1] == b'/') && go(&p[3..], &t[i..]))
            }
            Some(b'*') if p.starts_with(b"**") => (0..=t.len()).any(|i| go(&p[2..], &t[i..])),
            Some(b'*') => (0..=t.len())
                .take_while(|&i| i == 0 || t[i - 1] != b'/')
                .any(|i| go(&p[1..], &t[i..])),
            Some(b'?') => !t.is_empty() && t[0] != b'/' && go(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && go(&p[1..], &t[1..]),
        }
    }
    go(pattern.as_bytes(), text.as_bytes())
}

fn match_extension(lower_base: &str) -> Option<&'static FileFormat> {
    let registry = registry();
    let last = lower_base.rfind('.')?;
    if let Some(second) = lower_base[..last].rfind('.')
        && let Some(&index) = registry.by_extension.get(&lower_base[second..])
    {
        return Some(&registry.formats[index]);
    }
    registry
        .by_extension
        .get(&lower_base[last..])
        .map(|&index| &registry.formats[index])
}

impl FileFormat {
    /// `isKnownFileFormat`.
    pub fn is_known(&self) -> bool {
        self.id != unknown().id
    }
    /// `getSemanticKindForFormat`.
    pub fn semantic_kind(&self) -> &str {
        if let Some(kind) = &self.semantic_kind {
            assert!(
                SEMANTIC_KINDS.contains(&kind.as_str()),
                "Unknown semantic kind for file format {}: {kind}",
                self.id
            );
            return kind;
        }
        match self.default_viewer.as_str() {
            "markdown-editor" => return "markdown",
            "html-artifact" => return "html",
            "app-preview" => return "app",
            "image-preview" => return "image",
            "audio-preview" => return "audio",
            "video-preview" => return "video",
            "pdf-preview" => return "pdf",
            "csv-table" => return "spreadsheet",
            _ => {}
        }
        match self.category {
            Category::Markdown => "markdown",
            Category::App => "app",
            Category::Image => "image",
            Category::Audio => "audio",
            Category::Video => "video",
            Category::Archive => "archive",
            Category::Document => "document",
            Category::Binary => "binary",
            Category::Text => "text",
            Category::Code | Category::Data => "code",
        }
    }
    /// `isTextLikeFileFormat`.
    pub fn is_text_like(&self) -> bool {
        // A whiteboard is JSON text, opened by its own editor.
        if self.id == "excalidraw" {
            return true;
        }
        matches!(
            self.category,
            Category::Markdown | Category::Text | Category::Code
        ) || self.default_viewer == "csv-table"
            || (self.category == Category::Data && self.default_viewer == "monaco-code")
    }
    /// The registered extension a name carries (longest first), without dot.
    fn extension_in(&self, name: &str) -> Option<String> {
        let lower = basename(name).to_lowercase();
        let mut extensions: Vec<String> =
            self.extensions.iter().map(|e| e.to_lowercase()).collect();
        extensions.sort_by_key(|e| std::cmp::Reverse(e.len()));
        extensions
            .into_iter()
            .find(|e| lower.ends_with(e.as_str()))
            .map(|e| e.trim_start_matches('.').to_owned())
    }
}

/// `getFileSemanticKind`: the format's kind, else the host's node type.
pub fn semantic_kind(name: &str, node_type: Option<&str>, mime: Option<&str>) -> String {
    let format = resolve(Some(name), mime);
    if format.is_known() {
        return format.semantic_kind().to_owned();
    }
    node_type
        .filter(|t| SEMANTIC_KINDS.contains(t))
        .unwrap_or("file")
        .to_owned()
}
/// `FILE_SEMANTIC_KINDS`.
pub const SEMANTIC_KINDS: &[&str] = &[
    "folder",
    "app",
    "context-map",
    "workflow",
    "whiteboard",
    "markdown",
    "json",
    "html",
    "image",
    "audio",
    "pdf",
    "video",
    "word",
    "excel",
    "spreadsheet",
    "database",
    "presentation",
    "archive",
    "document",
    "binary",
    "code",
    "text",
    "file",
];

/// `getResolvedFileExtension`: the concrete registered extension a name or
/// MIME type represents, so family formats (doc/docx) stay data driven.
pub fn resolved_extension(
    name: Option<&str>,
    mime: Option<&str>,
    format: &FileFormat,
) -> Option<String> {
    if let Some(extension) = name.and_then(|n| format.extension_in(n)) {
        return Some(extension);
    }
    let mime = normalize_mime(mime?);
    format
        .mime_types_by_extension
        .iter()
        .find(|(_, m)| m.to_lowercase() == mime)
        .map(|(e, _)| e.trim_start_matches('.').to_owned())
}

/// `getPreferredMimeType`.
pub fn preferred_mime(name: &str) -> Option<&'static str> {
    let format = of(name);
    if let Some(extension) = format.extension_in(name)
        && let Some(mime) = format.mime_types_by_extension.get(&format!(".{extension}"))
    {
        return Some(mime);
    }
    format.mime_types.first().map(String::as_str)
}

/// Explicit registry MIME rules take precedence over a transport's fallback
/// suffix table, including compound suffixes. Match the filesystem host's
/// UTF-8 declaration for text/data formats without changing binary formats.
pub fn explicit_response_mime(name: &str) -> Option<&'static str> {
    type Headers = HashMap<&'static str, BTreeMap<&'static str, String>>;
    static HEADERS: OnceLock<Headers> = OnceLock::new();
    let format = of(name);
    let extension = format.extension_in(name)?;
    HEADERS
        .get_or_init(|| {
            all()
                .iter()
                .map(|format| {
                    let utf8 = matches!(
                        format.category,
                        Category::Markdown | Category::Text | Category::Code | Category::Data
                    ) || matches!(
                        format.default_viewer.as_str(),
                        "html-artifact" | "monaco-code" | "csv-table" | "plain-text"
                    );
                    let headers = format
                        .mime_types_by_extension
                        .iter()
                        .map(|(extension, mime)| {
                            let header = if utf8 || mime.starts_with("text/") {
                                format!("{mime}; charset=utf-8")
                            } else {
                                mime.clone()
                            };
                            (extension.as_str(), header)
                        })
                        .collect();
                    (format.id.as_str(), headers)
                })
                .collect()
        })
        .get(format.id.as_str())?
        .get(format!(".{extension}").as_str())
        .map(String::as_str)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/editor/unit/po_contracts/formats/mod.rs"]
mod unit_tests;
