//! Unified Single-Source-of-Truth Artifact Policy across all crates
//! (`po-contracts`, `po-client`, `po-agent`, `po-file-bench`, `po-app`).
//!
//! Decouples **how** an artifact is produced (`write` tool, `file-change`,
//! shell `cat > demo.html`, Python script writing `chart.png`, Markdown link,
//! fenced block, or Cloud `RunArtifact`) from **how** Chat presents it and
//! **where** clicking opens it in the Right Sidebar.
use super::types::ArtifactKind;
use std::collections::HashSet;
use std::path::{Component, Path};

/// High-level semantic category for any file, link, or inline artifact surfaced
/// inside Agent Chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtifactCategory {
    Image,
    Html,
    InlineDiagram,
    Document,
    TableData,
    Media,
    Whiteboard,
    Code,
    WebUrl,
    Directory,
    Binary,
}

/// Presentation mode when an artifact appears as a standalone block paragraph
/// or inside the Turn Artifact Strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatBlockPresentation {
    /// Full inline image / gallery thumbnail rendered natively on GPU.
    InlineImage,
    /// Sandboxed offscreen HTML snapshot preview card + click to open interactive `HtmlViewer`.
    HtmlPreviewCard,
    /// Inline rendered Mermaid / SVG / diagram card with `[Preview | View source]`.
    InlineDiagramCard,
    /// Calm reading document preview card (title, excerpt/badge, click → Right Sidebar Viewer).
    DocumentPreviewCard,
    /// Compact structured table preview card (mini rows + row/col stats, click → Table/DB Viewer).
    TablePreviewCard,
    /// Audio/video media preview card (icon/badge + click → MediaViewer).
    MediaPreviewCard,
    /// Whiteboard/canvas preview card (click → WhiteboardViewer).
    WhiteboardPreviewCard,
    /// Quiet inline chip (used for source code, config, directories, and unknown binaries).
    CompactChip,
    /// Clean clickable web chip (never fetches remote URLs in the background).
    WebPreviewChip,
}

/// Presentation mode when a file or URL is mentioned inline inside prose.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatInlinePresentation {
    CompactChip,
}

/// Target surface opened when the user clicks an artifact card or chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClickTargetSurface {
    /// Right Sidebar `Surface::Preview` (Image, HTML, Markdown, PDF, Office, CSV, DB, Media, Code).
    Preview,
    /// Right Sidebar `Surface::Browser` (live embedded browser for `http://` / `https://`).
    Browser,
    /// Right Sidebar `Surface::Files` (locate folder in file tree).
    Files,
    /// External OS handler / Reveal in Finder / standalone preview window.
    External,
}

/// Authoritative presentation & discovery policy for a single artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtifactPolicy {
    pub category: ArtifactCategory,
    pub artifact_kind: Option<ArtifactKind>,
    /// Verified Lucide icon stem in `assets/icons/{name}.svg`.
    pub icon_name: &'static str,
    /// Short uppercase pill label shown on rich cards (e.g. `"HTML"`, `"PDF"`, `"CSV"`).
    pub badge_label: &'static str,
    pub block_mode: ChatBlockPresentation,
    pub inline_mode: ChatInlinePresentation,
    pub click_target: ClickTargetSurface,
    /// Whether Turn-level Workspace FS-Diff discovery automatically surfaces
    /// newly created or modified files of this type (always `false` for source
    /// code, config, directories, and binaries so coding turns never spam).
    pub auto_surface_from_fs_diff: bool,
}

impl ArtifactPolicy {
    /// Returns `true` when standalone block references should upgrade from a
    /// bare link chip into a rich visual/structured preview card.
    pub const fn upgrades_standalone_block(self) -> bool {
        !matches!(
            self.block_mode,
            ChatBlockPresentation::CompactChip | ChatBlockPresentation::WebPreviewChip
        )
    }
}

/// Returns the canonical [`ArtifactPolicy`] for any file or directory path.
pub fn policy_for_path(raw_path: &str) -> ArtifactPolicy {
    let clean = strip_line_and_fragment(raw_path.trim());
    if clean.ends_with('/') {
        return DIRECTORY_POLICY;
    }
    let basename = clean.rsplit('/').next().unwrap_or(clean);
    let ext = extension_lower(basename);
    match ext.as_deref() {
        Some("html" | "htm") => HTML_POLICY,
        Some("svg") => SVG_POLICY,
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tiff" | "tif" | "avif") => {
            IMAGE_POLICY
        }
        Some("pdf") => PDF_POLICY,
        Some("md" | "mdx") => MARKDOWN_DOC_POLICY,
        Some("txt" | "rtf") => TEXT_DOC_POLICY,
        Some("doc" | "docx" | "odt" | "epub") => OFFICE_DOC_POLICY,
        Some("ppt" | "pptx" | "odp" | "key") => SLIDES_DOC_POLICY,
        Some("csv" | "tsv") => CSV_POLICY,
        Some("xls" | "xlsx" | "ods") => SHEET_POLICY,
        Some("sqlite" | "sqlite3" | "db" | "duckdb" | "parquet") => DATABASE_POLICY,
        Some("mp4" | "mov" | "webm" | "mkv" | "avi" | "m4v") => VIDEO_POLICY,
        Some("mp3" | "wav" | "m4a" | "ogg" | "flac" | "aac") => AUDIO_POLICY,
        Some("excalidraw" | "canvas") => WHITEBOARD_POLICY,
        Some("zip" | "tar" | "gz" | "tgz" | "7z" | "rar" | "bz2" | "xz") => ARCHIVE_POLICY,
        Some(code_ext) if is_code_extension(code_ext) => CODE_POLICY,
        None if is_known_code_basename(basename) => CODE_POLICY,
        _ => BINARY_POLICY,
    }
}

/// Returns the canonical [`ArtifactPolicy`] for an `http://` or `https://` URL.
pub fn policy_for_url(url: &str) -> ArtifactPolicy {
    let lower = url.trim().to_ascii_lowercase();
    let badge = if lower.starts_with("http://localhost")
        || lower.starts_with("http://127.0.0.1")
        || lower.starts_with("https://localhost")
    {
        "LOCAL"
    } else {
        "WEB"
    };
    ArtifactPolicy {
        category: ArtifactCategory::WebUrl,
        artifact_kind: Some(ArtifactKind::WebUrl),
        icon_name: "globe-2",
        badge_label: badge,
        block_mode: ChatBlockPresentation::WebPreviewChip,
        inline_mode: ChatInlinePresentation::CompactChip,
        click_target: ClickTargetSurface::Browser,
        auto_surface_from_fs_diff: false,
    }
}

/// Returns the canonical [`ArtifactPolicy`] for a protocol-level [`ArtifactKind`].
pub fn policy_for_artifact_kind(kind: ArtifactKind) -> ArtifactPolicy {
    match kind {
        ArtifactKind::Image => IMAGE_POLICY,
        ArtifactKind::Html => HTML_POLICY,
        ArtifactKind::Svg => SVG_POLICY,
        ArtifactKind::Document => PDF_POLICY,
        ArtifactKind::TableData => CSV_POLICY,
        ArtifactKind::Media => VIDEO_POLICY,
        ArtifactKind::Whiteboard => WHITEBOARD_POLICY,
        ArtifactKind::WebUrl => policy_for_url("https://example.com"),
    }
}

const IMAGE_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Image,
    artifact_kind: Some(ArtifactKind::Image),
    icon_name: "image",
    badge_label: "IMAGE",
    block_mode: ChatBlockPresentation::InlineImage,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const SVG_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Image,
    artifact_kind: Some(ArtifactKind::Svg),
    icon_name: "image",
    badge_label: "SVG",
    block_mode: ChatBlockPresentation::InlineImage,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const HTML_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Html,
    artifact_kind: Some(ArtifactKind::Html),
    icon_name: "globe-2",
    badge_label: "HTML",
    block_mode: ChatBlockPresentation::HtmlPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const PDF_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Document,
    artifact_kind: Some(ArtifactKind::Document),
    icon_name: "file-text",
    badge_label: "PDF",
    block_mode: ChatBlockPresentation::DocumentPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const MARKDOWN_DOC_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Document,
    artifact_kind: Some(ArtifactKind::Document),
    icon_name: "file-text",
    badge_label: "MD",
    block_mode: ChatBlockPresentation::DocumentPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    // Keep coding turns editing README.md / CHANGELOG.md quiet unless explicitly linked.
    auto_surface_from_fs_diff: false,
};

const TEXT_DOC_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Document,
    artifact_kind: Some(ArtifactKind::Document),
    icon_name: "file-text",
    badge_label: "DOC",
    block_mode: ChatBlockPresentation::DocumentPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: false,
};

const OFFICE_DOC_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Document,
    artifact_kind: Some(ArtifactKind::Document),
    icon_name: "file-text",
    badge_label: "DOC",
    block_mode: ChatBlockPresentation::DocumentPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const SLIDES_DOC_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Document,
    artifact_kind: Some(ArtifactKind::Document),
    icon_name: "file-text",
    badge_label: "SLIDES",
    block_mode: ChatBlockPresentation::DocumentPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const CSV_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::TableData,
    artifact_kind: Some(ArtifactKind::TableData),
    icon_name: "table-2",
    badge_label: "CSV",
    block_mode: ChatBlockPresentation::TablePreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const SHEET_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::TableData,
    artifact_kind: Some(ArtifactKind::TableData),
    icon_name: "table-2",
    badge_label: "SHEET",
    block_mode: ChatBlockPresentation::TablePreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const DATABASE_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::TableData,
    artifact_kind: Some(ArtifactKind::TableData),
    icon_name: "database",
    badge_label: "DATA",
    block_mode: ChatBlockPresentation::TablePreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: false,
};

const VIDEO_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Media,
    artifact_kind: Some(ArtifactKind::Media),
    icon_name: "play",
    badge_label: "VIDEO",
    block_mode: ChatBlockPresentation::MediaPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const AUDIO_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Media,
    artifact_kind: Some(ArtifactKind::Media),
    icon_name: "play",
    badge_label: "AUDIO",
    block_mode: ChatBlockPresentation::MediaPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const WHITEBOARD_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Whiteboard,
    artifact_kind: Some(ArtifactKind::Whiteboard),
    icon_name: "layers",
    badge_label: "CANVAS",
    block_mode: ChatBlockPresentation::WhiteboardPreviewCard,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: true,
};

const CODE_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Code,
    artifact_kind: None,
    icon_name: "code-xml",
    badge_label: "CODE",
    block_mode: ChatBlockPresentation::CompactChip,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Preview,
    auto_surface_from_fs_diff: false,
};

const DIRECTORY_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Directory,
    artifact_kind: None,
    icon_name: "folder",
    badge_label: "FOLDER",
    block_mode: ChatBlockPresentation::CompactChip,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::Files,
    auto_surface_from_fs_diff: false,
};

const ARCHIVE_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Binary,
    artifact_kind: None,
    icon_name: "archive",
    badge_label: "ARCHIVE",
    block_mode: ChatBlockPresentation::CompactChip,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::External,
    auto_surface_from_fs_diff: false,
};

const BINARY_POLICY: ArtifactPolicy = ArtifactPolicy {
    category: ArtifactCategory::Binary,
    artifact_kind: None,
    icon_name: "file",
    badge_label: "FILE",
    block_mode: ChatBlockPresentation::CompactChip,
    inline_mode: ChatInlinePresentation::CompactChip,
    click_target: ClickTargetSurface::External,
    auto_surface_from_fs_diff: false,
};

fn is_code_extension(ext: &str) -> bool {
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
            | "kts"
            | "swift"
            | "c"
            | "cc"
            | "cpp"
            | "cxx"
            | "h"
            | "hpp"
            | "cs"
            | "php"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "ps1"
            | "sql"
            | "css"
            | "scss"
            | "sass"
            | "less"
            | "json"
            | "jsonc"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "lock"
            | "ini"
            | "cfg"
            | "conf"
            | "env"
            | "graphql"
            | "gql"
            | "proto"
            | "tf"
            | "hcl"
            | "vue"
            | "svelte"
            | "astro"
            | "lua"
            | "zig"
            | "nim"
            | "ex"
            | "exs"
            | "erl"
            | "hs"
            | "ml"
            | "r"
            | "jl"
            | "dart"
            | "scala"
            | "gradle"
            | "cmake"
            | "dockerfile"
    )
}

fn is_known_code_basename(name: &str) -> bool {
    matches!(
        name,
        "Makefile"
            | "Dockerfile"
            | "Containerfile"
            | "Justfile"
            | "Rakefile"
            | "Gemfile"
            | "Podfile"
            | "Vagrantfile"
            | "CMakeLists.txt"
            | "BUILD"
            | "WORKSPACE"
            | ".gitignore"
            | ".gitattributes"
            | ".editorconfig"
    )
}

/// Returns `true` when a workspace-relative path sits inside a noisy build,
/// dependency, VCS, or temporary directory and must never auto-surface from
/// Turn FS-Diff discovery.
pub fn is_ignored_workspace_artifact_path(rel_path: &str) -> bool {
    let normalized = rel_path.replace('\\', "/");
    for segment in normalized.split('/').filter(|s| !s.is_empty()) {
        if is_ignored_directory_segment(segment) {
            return true;
        }
    }
    let basename = normalized.rsplit('/').next().unwrap_or("");
    if basename.is_empty()
        || basename.starts_with('.')
        || basename.ends_with('~')
        || basename.ends_with(".tmp")
        || basename.ends_with(".swp")
        || basename.ends_with(".swo")
        || basename.ends_with(".part")
        || basename.ends_with(".crdownload")
    {
        return true;
    }
    false
}

/// Returns `true` when a directory name should be skipped entirely during
/// bounded workspace artifact snapshotting.
pub fn is_ignored_directory_segment(name: &str) -> bool {
    if name.starts_with('.') {
        return true;
    }
    matches!(
        name,
        "node_modules"
            | "target"
            | "dist"
            | "build"
            | "out"
            | "coverage"
            | "vendor"
            | "__pycache__"
            | "venv"
            | "Pods"
            | "DerivedData"
            | "tmp"
            | "temp"
            | "cache"
    )
}

/// Normalizes any workspace path (`file://`, relative `./a/b.html`, absolute
/// path inside `workspace_root`, or Cloud `/workspace/...`) into a canonical
/// forward-slash relative path for deduplication and Channel 2 fetches.
pub fn normalize_artifact_rel_path(raw: &str, workspace_root: Option<&Path>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
        || trimmed.starts_with("mailto:")
    {
        return None;
    }
    let decoded = if trimmed.starts_with("file://") {
        // Browser clients have no native filesystem authority. A file URL
        // cannot name an artifact on a remote computer.
        #[cfg(target_arch = "wasm32")]
        return None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let parsed = url::Url::parse(trimmed).ok()?;
            if parsed.scheme() != "file" {
                return None;
            }
            parsed.to_file_path().ok()?.to_string_lossy().into_owned()
        }
    } else {
        trimmed.to_owned()
    };
    let clean = strip_line_and_fragment(&decoded).trim();
    if clean.is_empty() || clean.contains("://") {
        return None;
    }

    let rel = extract_relative_candidate(clean, workspace_root)?;
    sanitize_relative_segments(&rel)
}

/// Extracts workspace-relative paths that the assistant explicitly surfaced as
/// standalone artifact blocks in its Markdown reply (standalone `[label](href)`,
/// `![alt](src)`, or standalone `` `path.ext` `` lines), excluding fenced code
/// blocks.
///
/// Used by Turn FS-Diff discovery so an artifact already upgraded in-place in
/// the Markdown reply is never duplicated in the Turn Artifact Strip.
pub fn extract_explicit_markdown_artifact_paths(
    markdown: &str,
    workspace_root: Option<&Path>,
) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut in_fence = false;
    let mut fence_marker: Option<char> = None;

    for raw_line in markdown.lines() {
        let trimmed = raw_line.trim();
        if let Some(ch) = detect_fence_delimiter(trimmed) {
            if !in_fence {
                in_fence = true;
                fence_marker = Some(ch);
            } else if fence_marker == Some(ch) {
                in_fence = false;
                fence_marker = None;
            }
            continue;
        }
        if in_fence || trimmed.is_empty() {
            continue;
        }

        // 1. Any Markdown image `![alt](src)` anywhere on the line renders inline.
        let mut cursor = trimmed;
        while let Some(img_start) = cursor.find("![") {
            let after_bang = &cursor[img_start + 2..];
            if let Some(close_bracket) = after_bang.find("](") {
                let after_open = &after_bang[close_bracket + 2..];
                if let Some(close_paren) = after_open.find(')') {
                    let href = extract_markdown_href(&after_open[..close_paren]);
                    if let Some(rel) = normalize_artifact_rel_path(href, workspace_root)
                        && policy_for_path(&rel).upgrades_standalone_block()
                    {
                        out.insert(rel);
                    }
                    cursor = &after_open[close_paren + 1..];
                    continue;
                }
            }
            break;
        }

        // 2. Standalone link or inline-code path line (optionally wrapped in ** or *).
        let unwrapped = unwrap_emphasis(trimmed);
        if let Some(href) = parse_standalone_markdown_link(unwrapped)
            && let Some(rel) = normalize_artifact_rel_path(href, workspace_root)
            && policy_for_path(&rel).upgrades_standalone_block()
        {
            out.insert(rel);
            continue;
        }
        if let Some(code_path) = parse_standalone_inline_code(unwrapped)
            && let Some(rel) = normalize_artifact_rel_path(code_path, workspace_root)
            && policy_for_path(&rel).upgrades_standalone_block()
        {
            out.insert(rel);
        }
    }
    out
}

/// Fast, allocation-light HTML `<title>...</title>` extractor usable across
/// `po-client` and `po-agent` without pulling in `po-file-bench`.
pub fn extract_html_title_fast(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start_tag = lower.find("<title")?;
    let after_open = html[start_tag..].find('>')?;
    let content_start = start_tag + after_open + 1;
    let end_rel = lower[content_start..].find("</title>")?;
    let raw = &html[content_start..content_start + end_rel];
    let decoded = raw
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    let collapsed: String = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(truncate_chars(trimmed, 120))
}

/// Extracts up to `max_lines` clean preview lines from a Markdown or plain-text
/// document (skipping YAML frontmatter and decorative rules).
pub fn extract_markdown_excerpt(text: &str, max_lines: usize, max_chars: usize) -> Vec<String> {
    if max_lines == 0 || max_chars == 0 {
        return Vec::new();
    }
    let mut lines = text.lines().peekable();
    // Skip leading YAML frontmatter (`--- ... ---`).
    if lines.peek().is_some_and(|l| l.trim() == "---") {
        lines.next();
        for line in lines.by_ref() {
            let t = line.trim();
            if t == "---" || t == "..." {
                break;
            }
        }
    }
    let mut out = Vec::new();
    for raw in lines {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("```")
            || trimmed.chars().all(|c| matches!(c, '-' | '=' | '*' | '_'))
        {
            continue;
        }
        let cleaned = trimmed
            .trim_start_matches('#')
            .trim_start_matches('>')
            .trim();
        if cleaned.is_empty() {
            continue;
        }
        out.push(truncate_chars(cleaned, max_chars));
        if out.len() >= max_lines {
            break;
        }
    }
    out
}

/// Compact table preview extracted from a CSV/TSV file for Chat cards.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvPreviewSummary {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
    pub total_cols: usize,
}

/// Parses a lightweight bounded preview of a CSV or TSV text payload.
pub fn extract_csv_preview(
    text: &str,
    delimiter: char,
    max_rows: usize,
    max_cols: usize,
) -> Option<CsvPreviewSummary> {
    if max_cols == 0 {
        return None;
    }
    let mut non_empty = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let header_line = non_empty.next()?;
    let full_headers = split_delimited_row(header_line, delimiter);
    if full_headers.is_empty() {
        return None;
    }
    let total_cols = full_headers.len();
    let headers: Vec<String> = full_headers
        .into_iter()
        .take(max_cols)
        .map(|cell| truncate_chars(&cell, 28))
        .collect();

    let mut rows = Vec::new();
    let mut total_rows = 0usize;
    for line in non_empty {
        total_rows += 1;
        if rows.len() < max_rows {
            let cells = split_delimited_row(line, delimiter)
                .into_iter()
                .take(max_cols)
                .map(|cell| truncate_chars(&cell, 28))
                .collect();
            rows.push(cells);
        }
    }
    Some(CsvPreviewSummary {
        headers,
        rows,
        total_rows,
        total_cols,
    })
}

fn split_delimited_row(line: &str, delimiter: char) -> Vec<String> {
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            if in_quotes && chars.peek() == Some(&'"') {
                chars.next();
                current.push('"');
            } else {
                in_quotes = !in_quotes;
            }
        } else if c == delimiter && !in_quotes {
            cells.push(current.trim().to_owned());
            current.clear();
        } else {
            current.push(c);
        }
    }
    cells.push(current.trim().to_owned());
    cells
}

fn strip_line_and_fragment(raw: &str) -> &str {
    let no_hash = raw.split('#').next().unwrap_or(raw);
    let no_query = no_hash.split('?').next().unwrap_or(no_hash);
    // Strip trailing `:line` or `:line:col` anchors (preserve Windows drive `C:\`).
    let bytes = no_query.as_bytes();
    if let Some(colon) = no_query.rfind(':')
        && colon > 1
    {
        let tail = &no_query[colon + 1..];
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            let head = &no_query[..colon];
            if let Some(colon2) = head.rfind(':')
                && colon2 > 1
                && head[colon2 + 1..].bytes().all(|b| b.is_ascii_digit())
                && !head[colon2 + 1..].is_empty()
            {
                return &head[..colon2];
            }
            if !bytes.is_empty() {
                return head;
            }
        }
    }
    no_query
}

fn extension_lower(name: &str) -> Option<String> {
    let (_, ext) = name.rsplit_once('.')?;
    if ext.is_empty() || ext.len() > 12 {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

fn extract_relative_candidate(cleaned: &str, workspace_root: Option<&Path>) -> Option<String> {
    for prefix in ["/workspace/repo/", "/workspace/"] {
        if let Some(rest) = cleaned.strip_prefix(prefix) {
            return Some(rest.to_owned());
        }
    }
    let path = Path::new(cleaned);
    if path.is_absolute() {
        let root = workspace_root?;
        if let Ok(stripped) = path.strip_prefix(root) {
            return Some(stripped.to_string_lossy().replace('\\', "/"));
        }
        if let (Ok(canon_root), Ok(canon_path)) = (root.canonicalize(), path.canonicalize())
            && let Ok(stripped) = canon_path.strip_prefix(&canon_root)
        {
            return Some(stripped.to_string_lossy().replace('\\', "/"));
        }
        return None;
    }
    Some(cleaned.replace('\\', "/"))
}

fn sanitize_relative_segments(raw: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for component in Path::new(raw).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if !s.is_empty() {
                    parts.push(s);
                }
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn detect_fence_delimiter(trimmed: &str) -> Option<char> {
    if trimmed.starts_with("```") {
        Some('`')
    } else if trimmed.starts_with("~~~") {
        Some('~')
    } else {
        None
    }
}

fn unwrap_emphasis(s: &str) -> &str {
    let mut cur = s.trim();
    loop {
        if let Some(inner) = cur.strip_prefix("**").and_then(|x| x.strip_suffix("**")) {
            cur = inner.trim();
        } else if let Some(inner) = cur.strip_prefix("__").and_then(|x| x.strip_suffix("__")) {
            cur = inner.trim();
        } else if let Some(inner) = cur.strip_prefix('*').and_then(|x| x.strip_suffix('*'))
            && !inner.starts_with('*')
        {
            cur = inner.trim();
        } else if let Some(inner) = cur.strip_prefix('_').and_then(|x| x.strip_suffix('_'))
            && !inner.starts_with('_')
        {
            cur = inner.trim();
        } else {
            break;
        }
    }
    cur
}

fn parse_standalone_markdown_link(s: &str) -> Option<&str> {
    let rest = s.strip_prefix('[')?;
    let sep = rest.find("](")?;
    let after = &rest[sep + 2..];
    let href_body = after.strip_suffix(')')?;
    if href_body.contains(')') {
        return None;
    }
    let href = extract_markdown_href(href_body);
    (!href.is_empty()).then_some(href)
}

fn parse_standalone_inline_code(s: &str) -> Option<&str> {
    let inner = s.strip_prefix('`')?.strip_suffix('`')?;
    if inner.is_empty() || inner.contains('`') || inner.chars().any(char::is_whitespace) {
        return None;
    }
    Some(inner)
}

fn extract_markdown_href(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('<').and_then(|x| x.strip_suffix('>')) {
        return inner.trim();
    }
    trimmed.split_whitespace().next().unwrap_or("")
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let taken: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}
