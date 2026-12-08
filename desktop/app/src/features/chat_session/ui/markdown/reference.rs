//! Semantic reference classifier for Agent Chat Markdown: turns raw file links,
//! `file://` URIs, inline-code workspace file mentions, and web URLs into clean
//! clickable chip metadata (concise label, type icon, full-path/URL tooltip,
//! and typed navigation target), and resolves local inline image previews.
use super::ast::safe_href;
use std::path::{Path, PathBuf};

/// Prefix used inside `RichText` link target strings so the markdown click
/// router distinguishes workspace/local file targets from `http(s):` / `mailto:`.
pub(super) const FILE_TARGET_PREFIX: &str = "po-file:";

/// Visual icon category for a file reference chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileChipKind {
    Image,
    Code,
    Document,
    Html,
    Pdf,
    Sheet,
    Folder,
    Generic,
}

impl FileChipKind {
    /// Lucide icon name from `assets/icons/{name}.svg`.
    pub(super) fn icon_name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Code | Self::Html => "code-xml",
            Self::Document | Self::Pdf => "file-text",
            Self::Sheet => "table-2",
            Self::Folder => "folder",
            Self::Generic => "file",
        }
    }
}

/// Typed navigation target for a clickable Markdown chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    /// Local or workspace file path (without `file://` or `#L..`/`:line`),
    /// optionally paired with a line anchor for display.
    File {
        path: String,
        line: Option<String>,
        kind: FileChipKind,
    },
    /// Validated `http://` or `https://` web URL (opens in Right Sidebar Browser).
    Web { url: String },
    /// Validated `mailto:` URL.
    Mailto(String),
}

impl Target {
    /// Lucide icon name for this chip target.
    pub(super) fn icon_name(&self) -> &'static str {
        match self {
            Self::File { kind, .. } => kind.icon_name(),
            Self::Web { .. } => "globe-2",
            Self::Mailto(_) => "link-2",
        }
    }

    /// Encodes the target for `RichText` link routing.
    pub(super) fn encode_for_rich_text(&self) -> String {
        match self {
            Self::File { path, .. } => format!("{FILE_TARGET_PREFIX}{path}"),
            Self::Web { url } => url.clone(),
            Self::Mailto(url) => url.clone(),
        }
    }
}

/// Presentation metadata for one clickable inline reference chip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReferenceChip {
    /// Short, scannable label displayed on the chip (`完整 SVG`, `table.rs:230`, `localhost:3000`).
    pub(super) label: String,
    /// Full path or URL shown in the hover tooltip.
    pub(super) tooltip: String,
    pub(super) target: Target,
}

/// Classifies an explicit Markdown link `[label](href)` into a typed clickable
/// chip (web URL, `mailto:`, `file://` URI, or local/workspace file path).
/// Rejects unsafe schemes (`javascript:`, `data:`, etc.) and empty anchors.
pub(super) fn classify_link(href: &str, raw_label: &str) -> Option<ReferenceChip> {
    let trimmed = href.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return None;
    }
    if let Some(safe) = safe_href(trimmed) {
        let url = safe.to_string();
        if url.starts_with("mailto:") {
            let label = clean_mailto_label(raw_label, &url);
            return Some(ReferenceChip {
                label,
                tooltip: url.clone(),
                target: Target::Mailto(url),
            });
        }
        let label = clean_web_label(raw_label, &url);
        return Some(ReferenceChip {
            label,
            tooltip: url.clone(),
            target: Target::Web { url },
        });
    }
    // File target (`file://...` or local/workspace relative/absolute path).
    let (path, line) = parse_file_href(trimmed)?;
    let kind = classify_file_kind(&path);
    let label = clean_file_label(raw_label, &path, line.as_deref());
    let tooltip = format_file_tooltip(&path, line.as_deref());
    Some(ReferenceChip {
        label,
        tooltip,
        target: Target::File { path, line, kind },
    })
}

/// Upgrades an inline code span (`` `src/app/mod.rs:42` ``, `` `/Users/.../v1.html` ``,
/// `` `table.rs` ``) into a clickable file chip when it unambiguously names a file,
/// while leaving ordinary code identifiers, flags, and commands untouched.
pub(super) fn classify_inline_code_path(raw: &str) -> Option<ReferenceChip> {
    let text = raw.trim();
    if text.is_empty() || text.len() > 320 {
        return None;
    }
    // Never treat commands, expressions, quotes, globs, or flags as paths.
    if text.chars().any(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '(' | ')'
                    | '{'
                    | '}'
                    | '['
                    | ']'
                    | '<'
                    | '>'
                    | ';'
                    | '|'
                    | '&'
                    | '$'
                    | '*'
                    | '?'
                    | '='
                    | ','
                    | '\''
                    | '"'
                    | '`'
            )
    }) {
        return None;
    }
    if text.starts_with('-') || text.contains("::") {
        return None;
    }
    if text.starts_with("file://") {
        return classify_link(text, "");
    }
    if text.contains("://") {
        return None;
    }
    let (clean, line) = split_path_and_line(text);
    if clean.is_empty() {
        return None;
    }
    let path = clean.trim_end_matches(['/', '\\']);
    if path.is_empty() {
        return None;
    }
    let basename = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if basename.is_empty() || basename == "." || basename == ".." {
        return None;
    }
    let ext = extension_lower(basename);
    let has_known_ext = ext.as_deref().is_some_and(is_known_file_extension);
    let is_known_named = is_known_extensionless_file(basename);

    let accepted = if clean.starts_with("~/") || clean.starts_with("./") || clean.starts_with("../")
    {
        has_known_ext || is_known_named || clean.ends_with('/')
    } else if clean.starts_with('/') {
        // Guard against URL route paths like `/api/v1` or slash commands like `/swarm`:
        // require a real file extension, known filename, or concrete OS home/root prefix.
        has_known_ext
            || is_known_named
            || (clean.matches('/').count() >= 2
                && (clean.starts_with("/Users/")
                    || clean.starts_with("/home/")
                    || clean.starts_with("/tmp/")
                    || clean.starts_with("/var/")
                    || clean.starts_with("/opt/")
                    || clean.starts_with("/etc/")
                    || clean.starts_with("/Applications/")))
    } else if clean.contains('/') || clean.contains('\\') {
        // Workspace-relative or Windows absolute path (e.g. `src/app/mod.rs`, `C:\Users\dev\a.svg`).
        // Reject ratios like `13/12` or `a/b` by requiring a known extension or filename.
        has_known_ext || is_known_named
    } else {
        // Standalone filename like `table.rs`, `table.rs:230`, `Cargo.toml`, `v1.html`.
        has_known_ext && !basename.starts_with('.')
    };

    if !accepted {
        return None;
    }
    let final_path = clean.to_owned();
    let kind = classify_file_kind(&final_path);
    let label = short_file_label(&final_path, line.as_deref());
    let tooltip = format_file_tooltip(&final_path, line.as_deref());
    Some(ReferenceChip {
        label,
        tooltip,
        target: Target::File {
            path: final_path,
            line,
            kind,
        },
    })
}

/// Resolves a Markdown image `src` to an existing local image file on disk.
/// Remote `http://`/`https://` URLs are deliberately NEVER loaded to prevent
/// tracking pixels or ambient network fetches.
pub(super) fn resolve_local_image(src: &str, workspace_root: Option<&Path>) -> Option<PathBuf> {
    let trimmed = src.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
    {
        return None;
    }
    let (raw_path, _) = parse_file_href(trimmed)?;
    let ext = extension_lower(&raw_path)?;
    if !is_renderable_image_extension(&ext) {
        return None;
    }
    let candidate = expand_path(&raw_path, workspace_root)?;
    candidate.is_file().then_some(candidate)
}

/// Strips `#L10`, `#L10-L20`, `:42`, or `:42:5` from an agent file path so
/// workspace file opening always receives the clean filesystem path.
pub fn strip_file_line_anchor(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((path, _)) = parse_file_href(trimmed) {
        return path;
    }
    split_path_and_line(trimmed).0.to_owned()
}

fn parse_file_href(href: &str) -> Option<(String, Option<String>)> {
    if href.starts_with("file://") {
        let parsed = url::Url::parse(href).ok()?;
        if parsed.scheme() != "file" {
            return None;
        }
        let fragment = parsed.fragment().and_then(normalize_line_anchor);
        let path = parsed
            .to_file_path()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| {
                let raw = parsed.path();
                (!raw.is_empty()).then(|| raw.to_owned())
            })?;
        let (clean, line_from_path) = split_path_and_line(&path);
        return Some((clean.to_owned(), fragment.or(line_from_path)));
    }
    // Reject any other explicit URL scheme (`javascript:`, `ftp:`, `data:`, `ssh:`, etc.).
    if has_url_scheme(href) {
        return None;
    }
    let (clean, line) = split_path_and_line(href);
    if clean.is_empty() {
        return None;
    }
    let basename = clean
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("");
    let has_known_ext = extension_lower(basename)
        .as_deref()
        .is_some_and(is_known_file_extension);
    if clean.starts_with('/')
        || clean.starts_with("~/")
        || clean.starts_with("./")
        || clean.starts_with("../")
        || clean.contains('/')
        || clean.contains('\\')
        || has_known_ext
        || is_known_extensionless_file(basename)
    {
        return Some((clean.to_owned(), line));
    }
    None
}

fn has_url_scheme(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once(':') else {
        return false;
    };
    if scheme.is_empty() {
        return false;
    }
    // Windows drive letter (`C:\...` or `C:/...`) is a path, not a scheme.
    if scheme.len() == 1
        && scheme.chars().all(|c| c.is_ascii_alphabetic())
        && (rest.starts_with('/') || rest.starts_with('\\'))
    {
        return false;
    }
    // Path with `:line` anchor (`table.rs:42`) has a non-scheme left side or numeric right side.
    if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return false;
    }
    scheme
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
}

/// Splits trailing `#L10-L20` / `#10` or `:10` / `:10:5` line anchors off a path.
fn split_path_and_line(raw: &str) -> (&str, Option<String>) {
    if let Some((before, frag)) = raw.split_once('#') {
        let line = normalize_line_anchor(frag);
        let (clean, colon_line) = split_colon_line(before);
        return (clean, line.or(colon_line));
    }
    split_colon_line(raw)
}

fn split_colon_line(raw: &str) -> (&str, Option<String>) {
    // Handle `path:line:col` and `path:line` without touching Windows drive `C:/...`.
    let bytes = raw.as_bytes();
    let Some(last_colon) = raw.rfind(':') else {
        return (raw, None);
    };
    if last_colon <= 1 {
        return (raw, None);
    }
    let tail = &raw[last_colon + 1..];
    if !is_line_spec(tail) {
        return (raw, None);
    }
    let head = &raw[..last_colon];
    // Check if there is a second `:line` before `:col` (e.g. `foo.rs:42:5`).
    if let Some(prev_colon) = head.rfind(':')
        && prev_colon > 1
        && tail.chars().all(|c| c.is_ascii_digit())
    {
        let mid = &head[prev_colon + 1..];
        if !mid.is_empty() && mid.chars().all(|c| c.is_ascii_digit()) {
            let _ = bytes;
            return (&head[..prev_colon], Some(mid.to_owned()));
        }
    }
    (head, Some(tail.to_owned()))
}

fn normalize_line_anchor(frag: &str) -> Option<String> {
    let trimmed = frag.trim();
    if trimmed.is_empty() {
        return None;
    }
    if is_line_spec(trimmed) {
        return Some(trimmed.to_owned());
    }
    // `L10`, `L10-L20`, `L10-20`
    let rest = trimmed
        .strip_prefix('L')
        .or_else(|| trimmed.strip_prefix('l'))?;
    let mut parts = rest.split('-');
    let start = parts.next()?;
    if start.is_empty() || !start.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    match parts.next() {
        None => Some(format!("L{start}")),
        Some(end) if parts.next().is_none() => {
            let end = end
                .strip_prefix('L')
                .or_else(|| end.strip_prefix('l'))
                .unwrap_or(end);
            if !end.is_empty() && end.chars().all(|c| c.is_ascii_digit()) {
                Some(format!("L{start}-{end}"))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_line_spec(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if let Some((a, b)) = s.split_once('-') {
        !a.is_empty()
            && !b.is_empty()
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit())
    } else {
        s.chars().all(|c| c.is_ascii_digit())
    }
}

fn classify_file_kind(path: &str) -> FileChipKind {
    if path.ends_with('/') || path.ends_with('\\') {
        return FileChipKind::Folder;
    }
    match extension_lower(path).as_deref() {
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "avif" | "bmp" | "ico" | "heic") => {
            FileChipKind::Image
        }
        Some("html" | "htm") => FileChipKind::Html,
        Some("pdf") => FileChipKind::Pdf,
        Some("csv" | "tsv" | "xls" | "xlsx") => FileChipKind::Sheet,
        Some("md" | "mdx" | "txt" | "rtf" | "doc" | "docx") => FileChipKind::Document,
        Some(
            "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "go" | "rb" | "java" | "kt"
            | "swift" | "c" | "cc" | "cpp" | "h" | "hpp" | "cs" | "php" | "sh" | "bash" | "zsh"
            | "sql" | "css" | "scss" | "sass" | "less" | "json" | "toml" | "yaml" | "yml" | "xml"
            | "lock",
        ) => FileChipKind::Code,
        _ => FileChipKind::Generic,
    }
}

fn extension_lower(path: &str) -> Option<String> {
    let base = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()?;
    let (_, ext) = base.rsplit_once('.')?;
    if ext.is_empty() || ext.len() > 10 {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

fn is_renderable_image_extension(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg"
    )
}

fn is_known_file_extension(ext: &str) -> bool {
    matches!(
        ext,
        "rs" | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mjs"
            | "cjs"
            | "py"
            | "go"
            | "rb"
            | "java"
            | "kt"
            | "swift"
            | "c"
            | "cc"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "php"
            | "sh"
            | "bash"
            | "zsh"
            | "sql"
            | "html"
            | "htm"
            | "css"
            | "scss"
            | "sass"
            | "less"
            | "md"
            | "mdx"
            | "txt"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "svg"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "avif"
            | "bmp"
            | "ico"
            | "heic"
            | "pdf"
            | "csv"
            | "tsv"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "lock"
    )
}

fn is_known_extensionless_file(name: &str) -> bool {
    matches!(
        name,
        "Makefile" | "Dockerfile" | "LICENSE" | "CHANGELOG" | "README" | "Cargo.lock"
    )
}

fn clean_file_label(raw_label: &str, path: &str, line: Option<&str>) -> String {
    let trimmed = raw_label.trim();
    if !trimmed.is_empty() && !looks_like_raw_path(trimmed) {
        return trimmed.to_owned();
    }
    short_file_label(path, line)
}

fn looks_like_raw_path(label: &str) -> bool {
    label.starts_with("file://")
        || label.starts_with('/')
        || label.starts_with("~/")
        || label.starts_with("./")
        || label.starts_with("../")
        || label.contains('/')
        || label.contains('\\')
}

fn short_file_label(path: &str, line: Option<&str>) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed);
    let base = if path.ends_with('/') || path.ends_with('\\') {
        format!("{base}/")
    } else {
        base.to_owned()
    };
    match line {
        Some(line) if !line.is_empty() => format!("{base}:{line}"),
        _ => base,
    }
}

fn format_file_tooltip(path: &str, line: Option<&str>) -> String {
    match line {
        Some(line) if !line.is_empty() => format!("{path}:{line}"),
        _ => path.to_owned(),
    }
}

fn clean_web_label(raw_label: &str, url: &str) -> String {
    let trimmed = raw_label.trim();
    if !trimmed.is_empty()
        && !trimmed.starts_with("http://")
        && !trimmed.starts_with("https://")
        && !trimmed.starts_with("www.")
    {
        return trimmed.to_owned();
    }
    short_web_label(url)
}

fn short_web_label(url: &str) -> String {
    let Ok(parsed) = url::Url::parse(url) else {
        return url.to_owned();
    };
    let host = parsed.host_str().unwrap_or(url);
    let host = host.strip_prefix("www.").unwrap_or(host);
    let authority = match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    let path = parsed.path().trim_end_matches('/');
    if path.is_empty() {
        return authority;
    }
    let full = format!("{authority}{path}");
    if full.chars().count() <= 42 {
        full
    } else {
        let mut out: String = full.chars().take(39).collect();
        out.push('…');
        out
    }
}

fn clean_mailto_label(raw_label: &str, url: &str) -> String {
    let trimmed = raw_label.trim();
    if !trimmed.is_empty() && !trimmed.starts_with("mailto:") {
        return trimmed.to_owned();
    }
    url.strip_prefix("mailto:").unwrap_or(url).to_owned()
}

fn expand_path(raw: &str, workspace_root: Option<&Path>) -> Option<PathBuf> {
    if let Some(rest) = raw.strip_prefix("~/") {
        return Some(crate::platform::paths::home_dir().join(rest));
    }
    let p = Path::new(raw);
    if p.is_absolute() {
        return Some(p.to_path_buf());
    }
    let root = workspace_root?;
    let direct = root.join(p);
    if direct.is_file() {
        return Some(direct);
    }
    // Also check one level down (e.g. monorepo workspace with `puppy-one-rust/`).
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                let nested = entry.path().join(p);
                if nested.is_file() {
                    return Some(nested);
                }
            }
        }
    }
    Some(direct)
}
