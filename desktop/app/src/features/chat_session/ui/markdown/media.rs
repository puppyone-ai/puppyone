//! Unified Channel 2 media loader & bounded LRU image cache for Agent Chat.
//!
//! Renders workspace-relative Markdown images and tool-viewed image strips
//! through [`crate::workspace::Workspace::markdown_asset_bytes`] identically
//! across Local, Remote Host (`russh`), and Cloud workspaces — with zero
//! blocking I/O on the GPUI render thread and zero direct `std::fs` bypass.
//!
//! Also decodes inline base64 [`ActivityMedia`] payloads returned directly by
//! sandboxed/MCP tools (e.g. browser screenshots or generated plots).
//!
//! Every picture is made by a background job and kept by the app's picture
//! store (`ui::media::pictures`), which bounds them, hands the ones it lets
//! go of back to GPUI, and redraws the view that asked when one is ready.
//! Pictures are named by cheap identities (a path, a part id and length), so
//! asking for one on every frame costs a hash-map lookup.
use super::reference::{local_image_path, strip_file_line_anchor};
use crate::{
    agent::contract::dto::{ActivityMedia, Part},
    platform::media::{self, MAX_ANIMATION_FRAMES, SniffedMediaFormat, sniff_format_with_hint},
    ui::media::{
        ByteBudgetLru,
        pictures::{self, Picture, PictureKey},
        render_image_from_bgra, render_image_from_frames,
    },
    workspace::Workspace,
};
use base64::Engine as _;
use gpui::{App, EntityId, Global, ImageSource, RenderImage, Window};
use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Maximum single image byte budget fetched across Channel 2 (10 MiB).
pub const MAX_CHAT_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// Maximum HTML artifact source fetched across Channel 2 for Chat snapshot cards (256 KiB).
pub const MAX_CHAT_HTML_BYTES: usize = 256 * 1024;
const MAX_WORKSPACE_TEXT_CACHE_ENTRIES: usize = 64;
const MAX_WORKSPACE_TEXT_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_SINGLE_CHAT_IMAGE_DECODED_BYTES: usize = 12 * 1024 * 1024;
const CHAT_DISPLAY_MAX_PX: u32 = 1024;

type AssetLoader = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// Abstract Channel 2 media source injected into `TranscriptInput` /
/// `agent_markdown::RenderActions`.
///
/// Works identically over LocalFS, Remote Host (`DeviceFolder` over `russh`),
/// and Cloud (`Workspace::markdown_asset_bytes`), as well as mock in-memory
/// loaders in unit tests.
#[derive(Clone)]
pub struct WorkspaceMediaSource {
    cache_key: String,
    loader: AssetLoader,
}

impl fmt::Debug for WorkspaceMediaSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkspaceMediaSource")
            .field("cache_key", &self.cache_key)
            .finish_non_exhaustive()
    }
}

impl PartialEq for WorkspaceMediaSource {
    fn eq(&self, other: &Self) -> bool {
        self.cache_key == other.cache_key && Arc::ptr_eq(&self.loader, &other.loader)
    }
}

impl WorkspaceMediaSource {
    /// Wraps an admitted [`Workspace`] handle so all chat image reads traverse
    /// Channel 2 (`Workspace::markdown_asset_bytes`).
    pub fn from_workspace(workspace: Arc<Workspace>) -> Self {
        let key = if let Some(root) = workspace.local_root() {
            format!("ws:local:{}", root.display())
        } else if let Some(target) = workspace.agent_target() {
            format!("ws:cloud:{}", target.project)
        } else {
            format!("ws:ptr:{:p}", Arc::as_ptr(&workspace))
        };
        let loader: AssetLoader = Arc::new(move |rel_path: &str| {
            workspace
                .markdown_asset_bytes(Path::new(rel_path), MAX_CHAT_IMAGE_BYTES)
                .ok()
        });
        Self {
            cache_key: key,
            loader,
        }
    }

    /// Creates a media source from a custom off-thread byte loader (used by
    /// unit tests and synthetic adapters).
    #[allow(dead_code)]
    pub fn from_loader(
        cache_key: impl Into<String>,
        loader: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            cache_key: cache_key.into(),
            loader: Arc::new(loader),
        }
    }

    /// Stable cache namespace identifying the backing workspace.
    pub fn cache_key(&self) -> &str {
        &self.cache_key
    }

    /// Synchronously fetches raw bytes via the underlying Channel 2 loader.
    /// Call ONLY from a background executor thread or unit test.
    #[allow(dead_code)]
    pub(crate) fn load_bytes(&self, rel_path: &str) -> Option<Vec<u8>> {
        (self.loader)(rel_path)
    }
}

/// Non-blocking load state returned to GPUI views during `render()`.
#[derive(Clone)]
pub enum MediaLoadState {
    Pending,
    Ready(ImageSource),
    Missing,
}

impl From<Picture> for MediaLoadState {
    fn from(picture: Picture) -> Self {
        match picture {
            Picture::Pending => Self::Pending,
            Picture::Ready(image) => Self::Ready(ImageSource::Render(image)),
            Picture::Missing => Self::Missing,
        }
    }
}

/// Non-blocking UTF-8 text load state returned for Channel 2 HTML/SVG artifacts.
#[derive(Clone)]
pub enum TextLoadState {
    Pending,
    Ready(Arc<str>),
    Missing,
}

/// Normalizes an image reference (`src` in Markdown or tool `path`) into a
/// clean workspace-relative forward-slash path suitable for Channel 2
/// (`Workspace::markdown_asset_bytes`).
///
/// Accepts:
/// - relative paths (`assets/shot.png`, `./charts/out.svg`)
/// - `file://...` URIs pointing inside `workspace_root`
/// - local absolute paths inside `workspace_root`
/// - Cloud sandbox absolute paths (`/workspace/repo/...` or `/workspace/...`)
///
/// Rejects:
/// - `http://`, `https://`, `data:`, or other URL schemes
/// - path traversal (`..`), NUL bytes, or paths outside the workspace
/// - non-image extensions
pub fn normalize_workspace_media_path(raw: &str, workspace_root: Option<&Path>) -> Option<String> {
    normalize_workspace_path_matching(raw, workspace_root, is_renderable_image_ext)
}

/// Normalizes an HTML artifact path (`.html` / `.htm`) into a clean
/// workspace-relative forward-slash path suitable for Channel 2 reads.
pub fn normalize_workspace_html_path(raw: &str, workspace_root: Option<&Path>) -> Option<String> {
    normalize_workspace_path_matching(raw, workspace_root, is_renderable_html_ext)
}

fn normalize_workspace_path_matching(
    raw: &str,
    workspace_root: Option<&Path>,
    allow_ext: fn(&str) -> bool,
) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('\0')
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
    {
        return None;
    }

    let cleaned = strip_file_line_anchor(trimmed);
    let cleaned = cleaned.trim();
    if cleaned.is_empty() || cleaned.contains("://") {
        return None;
    }

    let rel = extract_relative_candidate(cleaned, workspace_root)?;
    let normalized = sanitize_relative_segments(&rel)?;
    let ext = extension_lower(&normalized)?;
    if !allow_ext(&ext) {
        return None;
    }
    Some(normalized)
}

fn extract_relative_candidate(cleaned: &str, workspace_root: Option<&Path>) -> Option<String> {
    // Cloud container mount prefixes (`/workspace/repo/...`, `/workspace/...`).
    for prefix in ["/workspace/repo/", "/workspace/"] {
        if let Some(rest) = cleaned.strip_prefix(prefix) {
            return Some(rest.to_owned());
        }
    }

    let path = Path::new(cleaned);
    // On Windows, POSIX-rooted paths like `/Users/dev/project/docs/arch.webp`
    // report `has_root() == true` while `is_absolute() == false` (no drive
    // prefix). Treat both OS-absolute and rooted paths as workspace candidates.
    if path.is_absolute() || path.has_root() {
        let root = workspace_root?;
        if let Ok(stripped) = path.strip_prefix(root) {
            return Some(stripped.to_string_lossy().replace('\\', "/"));
        }
        let norm_cleaned = cleaned.replace('\\', "/");
        let norm_root = root.to_string_lossy().replace('\\', "/");
        let norm_root = norm_root.trim_end_matches('/');
        if let Some(rest) = norm_cleaned
            .strip_prefix(norm_root)
            .and_then(|r| r.strip_prefix('/'))
        {
            return Some(rest.to_owned());
        }
        // Handle symlink-normalized roots on macOS (`/var` vs `/private/var`)
        // and canonicalized paths on Windows.
        if let (Ok(canon_root), Ok(canon_path)) = (
            crate::platform::paths::canonical_user_path(root),
            crate::platform::paths::canonical_user_path(path),
        ) && let Ok(stripped) = canon_path.strip_prefix(&canon_root)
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
                if s.is_empty() {
                    continue;
                }
                parts.push(s);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

fn extension_lower(path: &str) -> Option<String> {
    let base = path.rsplit('/').next()?;
    let (_, ext) = base.rsplit_once('.')?;
    if ext.is_empty() || ext.len() > 10 {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

pub(crate) fn is_renderable_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png"
            | "apng"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "avif"
            | "heic"
            | "heif"
            | "bmp"
            | "ico"
            | "tif"
            | "tiff"
            | "svg"
    )
}

pub(crate) fn is_renderable_html_ext(ext: &str) -> bool {
    matches!(ext, "html" | "htm")
}

/// Decodes raw image bytes into a GPUI [`ImageSource`] through the unified
/// `po-platform::media` + `po-ui::media` pipeline (PNG, JPEG, GIF, Animated
/// WebP, APNG, AVIF, HEIC, BMP, ICO, TIFF, and restricted SVG).
/// Decodes an image (or rasterises an SVG) for a chat card, at most
/// [`CHAT_DISPLAY_MAX_PX`] on its longest edge. Runs in picture jobs, never
/// on the foreground thread.
fn decode_picture(hint: &str, bytes: &[u8]) -> Option<Arc<RenderImage>> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_CHAT_IMAGE_BYTES {
        return None;
    }
    let format = sniff_format_with_hint(hint, bytes)?;
    if format == SniffedMediaFormat::Svg {
        let raster = media::svg::rasterize_svg(bytes, 2.0).ok()?;
        return render_image_from_bgra(raster.pixel_width, raster.pixel_height, raster.bgra, 0);
    }
    let decoded = media::decode_for_preview(
        Arc::from(bytes),
        Some(hint),
        MAX_CHAT_IMAGE_BYTES,
        CHAT_DISPLAY_MAX_PX,
        MAX_ANIMATION_FRAMES,
        MAX_SINGLE_CHAT_IMAGE_DECODED_BYTES,
    )
    .ok()?;
    render_image_from_frames(
        decoded
            .frames
            .into_iter()
            .map(|f| (f.width, f.height, f.bgra, f.delay_ms)),
    )
}

/// The bytes of a tool's inline media (base64, with or without a `data:`
/// prefix).
fn activity_media_bytes(media: &ActivityMedia) -> Option<Vec<u8>> {
    let raw = strip_data_uri_prefix(&media.data_base64);
    if raw.is_empty() {
        return None;
    }
    let compact: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .ok()
}

/// The picture a tool handed back inline (`part.media[index]`). A settled
/// part never changes, so its id, the index and the payload's length name
/// the picture; the job shares the part instead of copying the payload.
pub fn activity_media_picture(
    part: &Arc<Part>,
    index: usize,
    window: &mut Window,
    cx: &mut App,
) -> MediaLoadState {
    let Some(media) = part.media.get(index) else {
        return MediaLoadState::Missing;
    };
    let identity = (
        part.id.as_str(),
        index,
        media.mime_type.as_str(),
        media.data_base64.len(),
    );
    let key = PictureKey::new("chat-activity-media", identity);
    pictures::picture(key, window, cx, || {
        let part = part.clone();
        move || {
            let media = part.media.get(index)?;
            decode_picture(&media.mime_type, &activity_media_bytes(media)?)
        }
    })
    .into()
}

fn strip_data_uri_prefix(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("data:")
        && let Some((_, data)) = rest.split_once(";base64,")
    {
        return data.trim();
    }
    trimmed
}

/// The picture of a fenced SVG block. `place` names the block (its message
/// and position); a finished message never changes, so the place and the
/// source's length name the picture without hashing the source each frame.
pub fn inline_svg_picture(
    place: impl Hash,
    svg_source: &str,
    window: &mut Window,
    cx: &mut App,
) -> MediaLoadState {
    let trimmed = svg_source.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CHAT_HTML_BYTES {
        return MediaLoadState::Missing;
    }
    let key = PictureKey::new("chat-inline-svg", (place, trimmed.len()));
    pictures::picture(key, window, cx, || {
        let svg = trimmed.to_owned();
        move || decode_picture("image/svg+xml", svg.as_bytes())
    })
    .into()
}

/// A picture file on this computer that no workspace serves (a path outside
/// the chat's workspace): found, read and decoded in the background.
pub fn local_image(
    src: &str,
    workspace_root: Option<&Path>,
    window: &mut Window,
    cx: &mut App,
) -> MediaLoadState {
    let key = PictureKey::new("chat-local-image", (src, workspace_root));
    pictures::picture(key, window, cx, || {
        let src = src.to_owned();
        let root = workspace_root.map(Path::to_path_buf);
        move || {
            let path = resolve_local_image(&src, root.as_deref())?;
            if std::fs::metadata(&path).ok()?.len() > MAX_CHAT_IMAGE_BYTES {
                return None;
            }
            let bytes = std::fs::read(&path).ok()?;
            decode_picture(&path.to_string_lossy(), &bytes)
        }
    })
    .into()
}

/// Finds a Markdown image `src` on this computer's disk: core decides it is a
/// local image path; here it is resolved against home and the workspace.
/// Probes the disk: call it from a picture job or an event, never a frame.
pub(super) fn resolve_local_image(src: &str, workspace_root: Option<&Path>) -> Option<PathBuf> {
    let raw_path = local_image_path(src)?;
    let candidate = expand_path(&raw_path, workspace_root)?;
    candidate.is_file().then_some(candidate)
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

pub fn decode_activity_media_bytes(media: &ActivityMedia) -> Option<(&'static str, Vec<u8>)> {
    let bytes = activity_media_bytes(media)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_CHAT_IMAGE_BYTES {
        return None;
    }
    let ext = sniff_format_with_hint(&media.mime_type, &bytes)?.canonical_extension();
    Some((ext, bytes))
}

/// Materializes an unsaved inline artifact (`html`, `svg`, or inline image
/// bytes) into a deterministic content-hashed temporary file so clicking
/// "Open" launches our full interactive `HtmlViewer` / `ImageViewer` without
/// polluting the user's git working tree.
pub fn materialize_inline_preview_file(extension: &str, bytes: &[u8]) -> Option<PathBuf> {
    let ext = extension
        .trim()
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "html"
            | "htm"
            | "svg"
            | "png"
            | "apng"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "avif"
            | "heic"
            | "bmp"
            | "ico"
            | "tiff"
    ) || bytes.is_empty()
        || bytes.len() as u64 > MAX_CHAT_IMAGE_BYTES
    {
        return None;
    }
    let dir = std::env::temp_dir().join("puppyone-chat-previews");
    std::fs::create_dir_all(&dir).ok()?;
    let hash = blake3::hash(bytes);
    let path = dir.join(format!("artifact-{}.{ext}", &hash.to_hex()[..16]));
    if !path.is_file() {
        std::fs::write(&path, bytes).ok()?;
    }
    Some(path)
}

/// A workspace text file (an HTML artifact's source) read over Channel 2 in
/// the background; the views that asked are redrawn when it is read.
pub fn get_workspace_text(
    source: &WorkspaceMediaSource,
    rel_path: &str,
    window: &Window,
    cx: &mut App,
) -> TextLoadState {
    let view = window.current_view();
    let cache_key = format!("{}\0text\0{rel_path}", source.cache_key());
    let texts = workspace_texts(cx);
    if let Some(state) = texts.kept.get(&cache_key) {
        return state.clone();
    }
    if let Some(views) = texts.waiting.get_mut(&cache_key) {
        if !views.contains(&view) {
            views.push(view);
        }
        return TextLoadState::Pending;
    }
    texts.waiting.insert(cache_key.clone(), vec![view]);

    let loader = source.loader.clone();
    let rel_owned = rel_path.to_owned();
    cx.spawn(async move |cx| {
        let loaded = cx
            .background_executor()
            .spawn(async move {
                let bytes = (loader)(&rel_owned)?;
                if bytes.is_empty() || bytes.len() > MAX_CHAT_HTML_BYTES {
                    return None;
                }
                let text = String::from_utf8(bytes).ok()?;
                Some(Arc::<str>::from(text))
            })
            .await;

        let (state, bytes) = match loaded {
            Some(text) => {
                let len = text.len().max(1);
                (TextLoadState::Ready(text), len)
            }
            None => (TextLoadState::Missing, 64),
        };
        cx.update(|cx| {
            let texts = workspace_texts(cx);
            let _ = texts.kept.insert(cache_key.clone(), state, bytes);
            for view in texts.waiting.remove(&cache_key).unwrap_or_default() {
                cx.notify(view);
            }
        });
    })
    .detach();

    TextLoadState::Pending
}

/// A workspace picture read over Channel 2 and decoded in the background;
/// the views that asked are redrawn when it is ready.
pub fn get_workspace_image(
    source: &WorkspaceMediaSource,
    rel_path: &str,
    window: &mut Window,
    cx: &mut App,
) -> MediaLoadState {
    let key = PictureKey::new("chat-workspace-image", (source.cache_key(), rel_path));
    pictures::picture(key, window, cx, || {
        let loader = source.loader.clone();
        let rel_path = rel_path.to_owned();
        move || decode_picture(&rel_path, &loader(&rel_path)?)
    })
    .into()
}

/// Workspace texts read for chat cards, and the views waiting for each.
struct WorkspaceTexts {
    kept: ByteBudgetLru<String, TextLoadState>,
    waiting: HashMap<String, Vec<EntityId>>,
}

impl Global for WorkspaceTexts {}

fn workspace_texts(cx: &mut App) -> &mut WorkspaceTexts {
    if !cx.has_global::<WorkspaceTexts>() {
        cx.set_global(WorkspaceTexts {
            kept: ByteBudgetLru::new(MAX_WORKSPACE_TEXT_CACHE_ENTRIES, MAX_WORKSPACE_TEXT_CACHE_BYTES),
            waiting: HashMap::new(),
        });
    }
    cx.global_mut::<WorkspaceTexts>()
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use std::path::PathBuf;

    pub(super) fn sample_png_bytes() -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(2, 2, image::Rgba([0x24, 0x88, 0xEE, 0xFF]));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .expect("encode png");
        out
    }

    fn sample_svg_bytes() -> Vec<u8> {
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="black"/></svg>"#
            .to_vec()
    }

    #[test]
    fn normalize_workspace_media_path_handles_local_relative_cloud_and_rejects_unsafe() {
        let root = PathBuf::from("/Users/dev/project");

        assert_eq!(
            normalize_workspace_media_path("assets/chart.png", Some(&root)),
            Some("assets/chart.png".into())
        );
        assert_eq!(
            normalize_workspace_media_path("./assets/logo.svg", Some(&root)),
            Some("assets/logo.svg".into())
        );
        assert_eq!(
            normalize_workspace_media_path("/Users/dev/project/docs/arch.webp", Some(&root)),
            Some("docs/arch.webp".into())
        );
        assert_eq!(
            normalize_workspace_media_path("file:///Users/dev/project/shot.png", Some(&root)),
            Some("shot.png".into())
        );
        // Cloud sandbox mount paths normalize cleanly even without a local root.
        assert_eq!(
            normalize_workspace_media_path("/workspace/repo/out/preview.jpg", None),
            Some("out/preview.jpg".into())
        );
        assert_eq!(
            normalize_workspace_media_path("/workspace/screens/home.png", None),
            Some("screens/home.png".into())
        );

        // Unsafe / remote / traversal / non-image paths must be rejected.
        assert_eq!(
            normalize_workspace_media_path("https://example.com/pixel.png", Some(&root)),
            None
        );
        assert_eq!(
            normalize_workspace_media_path("http://localhost:3000/img.png", Some(&root)),
            None
        );
        assert_eq!(
            normalize_workspace_media_path("data:image/png;base64,AAAA", Some(&root)),
            None
        );
        assert_eq!(
            normalize_workspace_media_path("../secret.png", Some(&root)),
            None
        );
        assert_eq!(
            normalize_workspace_media_path("/etc/passwd.png", Some(&root)),
            None
        );
        assert_eq!(
            normalize_workspace_media_path("src/main.rs", Some(&root)),
            None
        );
    }

    #[test]
    fn decode_picture_decodes_png_and_svg_and_rejects_unknown() {
        let png = sample_png_bytes();
        assert!(decode_picture("shot.png", &png).is_some());
        assert!(decode_picture("image/png", &png).is_some());

        let svg = sample_svg_bytes();
        assert!(decode_picture("diagram.svg", &svg).is_some());
        assert!(decode_picture("image/svg+xml", &svg).is_some());

        assert!(decode_picture("empty.png", &[]).is_none());
        assert!(decode_picture("unknown.bin", b"not an image").is_none());
    }

    #[test]
    fn activity_media_decodes_base64_and_data_uri() {
        let decode_activity_media = |media: &ActivityMedia| {
            decode_picture(&media.mime_type, &activity_media_bytes(media)?)
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(sample_png_bytes());
        let plain = ActivityMedia {
            mime_type: "image/png".into(),
            data_base64: b64.clone(),
            alt: Some("Screen".into()),
        };
        assert!(decode_activity_media(&plain).is_some());

        let prefixed = ActivityMedia {
            mime_type: "image/png".into(),
            data_base64: format!("data:image/png;base64,{b64}"),
            alt: None,
        };
        assert!(decode_activity_media(&prefixed).is_some());

        let invalid = ActivityMedia {
            mime_type: "image/png".into(),
            data_base64: "!!!not-base64!!!".into(),
            alt: None,
        };
        assert!(decode_activity_media(&invalid).is_none());
    }

    #[test]
    fn bounded_lru_evicts_oldest_entries_beyond_capacity() {
        let mut cache = ByteBudgetLru::new(3, 1024);
        cache.insert("a".to_owned(), 1, 10);
        cache.insert("b".to_owned(), 2, 10);
        cache.insert("c".to_owned(), 3, 10);
        // Touch `a` so `b` becomes least-recently-used.
        assert_eq!(cache.get(&"a".to_owned()), Some(&1));
        cache.insert("d".to_owned(), 4, 10);

        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get(&"b".to_owned()), None);
        assert_eq!(cache.get(&"a".to_owned()), Some(&1));
        assert_eq!(cache.get(&"c".to_owned()), Some(&3));
        assert_eq!(cache.get(&"d".to_owned()), Some(&4));
    }

    #[test]
    fn decode_picture_decodes_multiframe_gif_via_unified_pipeline() {
        let mut raw = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut raw);
            let f0 = image::Frame::from_parts(
                image::RgbaImage::from_pixel(4, 4, image::Rgba([220, 40, 20, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(40, 1),
            );
            let f1 = image::Frame::from_parts(
                image::RgbaImage::from_pixel(4, 4, image::Rgba([20, 40, 220, 255])),
                0,
                0,
                image::Delay::from_numer_denom_ms(40, 1),
            );
            enc.encode_frames([f0, f1]).unwrap();
        }
        let decoded = decode_picture("anim.gif", &raw).expect("gif decodes");
        assert_eq!(decoded.frame_count(), 2);
        let bytes: usize = (0..2).filter_map(|f| decoded.as_bytes(f)).map(<[u8]>::len).sum();
        assert_eq!(bytes, 2 * 4 * 4 * 4);
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use super::unit_tests::sample_png_bytes;

    #[test]
    fn workspace_media_source_reads_via_abstract_workspace_provider() {
        let dir = tempfile::tempdir().expect("tempdir");
        let assets = dir.path().join("assets");
        std::fs::create_dir_all(&assets).expect("mkdir");
        let png = sample_png_bytes();
        std::fs::write(assets.join("preview.png"), &png).expect("write png");

        let ws = Workspace::open(dir.path()).expect("open workspace");
        let source = WorkspaceMediaSource::from_workspace(ws);
        let fetched = source
            .load_bytes("assets/preview.png")
            .expect("Channel 2 workspace read");
        assert_eq!(fetched, png);
        assert!(source.load_bytes("../escape.png").is_none());
        assert!(source.load_bytes("assets/missing.png").is_none());
    }
}
