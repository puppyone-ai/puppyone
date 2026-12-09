//! Unified Channel 2 media loader & bounded LRU image cache for Agent Chat.
//!
//! Renders workspace-relative Markdown images and tool-viewed image strips
//! through [`crate::workspace::Workspace::markdown_asset_bytes`] identically
//! across Local, Remote Host (`russh`), and Cloud workspaces — with zero
//! blocking I/O on the GPUI render thread and zero direct `std::fs` bypass.
//!
//! Also decodes inline base64 [`ActivityMedia`] payloads returned directly by
//! sandboxed/MCP tools (e.g. browser screenshots or generated plots).
use super::reference::strip_file_line_anchor;
use crate::{
    agent::contract::dto::ActivityMedia,
    platform::media::{self, MAX_ANIMATION_FRAMES, SniffedMediaFormat, sniff_format_with_hint},
    ui::media::{ByteBudgetLru, render_image_from_bgra, render_image_from_frames},
    workspace::Workspace,
};
use base64::Engine as _;
use gpui::{App, ImageSource, RenderImage, Window};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Maximum single image byte budget fetched across Channel 2 (10 MiB).
pub const MAX_CHAT_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// Maximum HTML artifact source fetched across Channel 2 for Chat snapshot cards (256 KiB).
pub const MAX_CHAT_HTML_BYTES: usize = 256 * 1024;
const MAX_WORKSPACE_CACHE_ENTRIES: usize = 128;
const MAX_WORKSPACE_CACHE_BYTES: usize = 48 * 1024 * 1024;
const MAX_WORKSPACE_TEXT_CACHE_ENTRIES: usize = 64;
const MAX_WORKSPACE_TEXT_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_INLINE_CACHE_ENTRIES: usize = 64;
const MAX_INLINE_CACHE_BYTES: usize = 32 * 1024 * 1024;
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

/// Thread-safe decoded Straight-BGRA image stored in the byte-budgeted LRU
/// caches and returned across `cx.background_executor()`.
#[derive(Clone)]
struct CachedImage {
    image: Arc<RenderImage>,
    bytes: usize,
}

impl CachedImage {
    fn to_image_source(&self) -> ImageSource {
        ImageSource::Render(self.image.clone())
    }
}

#[derive(Clone)]
enum CachedLoadState {
    Pending,
    Ready(CachedImage),
    Missing,
}

impl CachedLoadState {
    fn into_public(self) -> MediaLoadState {
        match self {
            Self::Pending => MediaLoadState::Pending,
            Self::Ready(img) => MediaLoadState::Ready(img.to_image_source()),
            Self::Missing => MediaLoadState::Missing,
        }
    }

    fn resident_bytes(&self) -> usize {
        match self {
            Self::Ready(img) => img.bytes.max(1),
            Self::Pending | Self::Missing => 64,
        }
    }

    fn into_render_image(self) -> Option<Arc<RenderImage>> {
        match self {
            Self::Ready(img) => Some(img.image),
            Self::Pending | Self::Missing => None,
        }
    }
}

/// Non-blocking load state returned to GPUI views during `render()`.
#[derive(Clone)]
pub enum MediaLoadState {
    Pending,
    Ready(ImageSource),
    Missing,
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
#[allow(dead_code)]
pub fn decode_image_bytes(hint: &str, bytes: &[u8]) -> Option<ImageSource> {
    decode_cached_image(hint, bytes).map(|img| img.to_image_source())
}

fn decode_cached_image(hint: &str, bytes: &[u8]) -> Option<CachedImage> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_CHAT_IMAGE_BYTES {
        return None;
    }
    let format = sniff_format_with_hint(hint, bytes)?;
    if format == SniffedMediaFormat::Svg {
        let raster = media::svg::rasterize_svg(bytes, 2.0).ok()?;
        let decoded_bytes = raster.bgra.len().max(1);
        let image =
            render_image_from_bgra(raster.pixel_width, raster.pixel_height, raster.bgra, 0)?;
        return Some(CachedImage {
            image,
            bytes: decoded_bytes,
        });
    }
    let decoded = media::decode_for_preview(
        Arc::from(bytes.to_vec()),
        Some(hint),
        MAX_CHAT_IMAGE_BYTES,
        CHAT_DISPLAY_MAX_PX,
        MAX_ANIMATION_FRAMES,
        MAX_SINGLE_CHAT_IMAGE_DECODED_BYTES,
    )
    .ok()?;
    let decoded_bytes = decoded.total_bytes().max(1);
    let image = render_image_from_frames(
        decoded
            .frames
            .into_iter()
            .map(|f| (f.width, f.height, f.bgra, f.delay_ms)),
    )?;
    Some(CachedImage {
        image,
        bytes: decoded_bytes,
    })
}

/// Decodes an inline [`ActivityMedia`] base64 image block into a cached GPUI
/// [`ImageSource`].
pub fn decode_activity_media(media: &ActivityMedia) -> Option<ImageSource> {
    let raw = strip_data_uri_prefix(&media.data_base64);
    if raw.is_empty() {
        return None;
    }
    let hash = blake3::hash(raw.as_bytes());
    let key = format!("{}:{}", media.mime_type, hash.to_hex());

    let cache = inline_media_cache();
    if let Ok(mut guard) = cache.lock()
        && let Some(hit) = guard.get(&key)
    {
        return hit.as_ref().map(CachedImage::to_image_source);
    }

    let compact: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .ok()
        .and_then(|bytes| decode_cached_image(&media.mime_type, &bytes));

    let resident = decoded.as_ref().map_or(64, |img| img.bytes.max(1));
    if let Ok(mut guard) = cache.lock() {
        let_go(guard.insert(key, decoded.clone(), resident));
    }
    decoded.map(|img| img.to_image_source())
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

/// Decodes raw inline SVG markup into a 2x Retina cached GPUI [`ImageSource`].
pub fn decode_inline_svg(svg_source: &str) -> Option<ImageSource> {
    let trimmed = svg_source.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_CHAT_HTML_BYTES {
        return None;
    }
    let hash = blake3::hash(trimmed.as_bytes());
    let key = format!("inline-svg:{}", hash.to_hex());

    let cache = inline_media_cache();
    if let Ok(mut guard) = cache.lock()
        && let Some(hit) = guard.get(&key)
    {
        return hit.as_ref().map(CachedImage::to_image_source);
    }

    let decoded = decode_cached_image("image/svg+xml", trimmed.as_bytes());
    let resident = decoded.as_ref().map_or(64, |img| img.bytes.max(1));
    if let Ok(mut guard) = cache.lock() {
        let_go(guard.insert(key, decoded.clone(), resident));
    }
    decoded.map(|img| img.to_image_source())
}

/// Decodes an [`ActivityMedia`] payload into raw bytes + canonical extension
/// for interactive full-size preview materialization.
pub fn decode_activity_media_bytes(media: &ActivityMedia) -> Option<(&'static str, Vec<u8>)> {
    let raw = strip_data_uri_prefix(&media.data_base64);
    if raw.is_empty() {
        return None;
    }
    let compact: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .ok()?;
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

/// Non-blocking bounded LRU lookup for a workspace-relative UTF-8 text/HTML
/// artifact across Channel 2 (`Workspace::markdown_asset_bytes`).
pub fn get_workspace_text(
    source: &WorkspaceMediaSource,
    rel_path: &str,
    cx: &App,
) -> TextLoadState {
    let cache_key = format!("{}\0text\0{rel_path}", source.cache_key());
    let cache = workspace_text_cache();
    {
        let Ok(mut guard) = cache.lock() else {
            return TextLoadState::Missing;
        };
        if let Some(state) = guard.get(&cache_key) {
            return state.clone();
        }
        let _ = guard.insert(cache_key.clone(), TextLoadState::Pending, 64);
    }

    let loader = source.loader.clone();
    let rel_owned = rel_path.to_owned();
    let key_for_task = cache_key;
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

        let (next_state, bytes) = match loaded {
            Some(text) => {
                let len = text.len().max(1);
                (TextLoadState::Ready(text), len)
            }
            None => (TextLoadState::Missing, 64),
        };
        if let Ok(mut guard) = workspace_text_cache().lock() {
            let _ = guard.insert(key_for_task, next_state, bytes);
        }
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();

    TextLoadState::Pending
}

/// Non-blocking bounded LRU lookup for a workspace-relative image across
/// Channel 2. Never blocks the UI thread: returns [`MediaLoadState::Pending`]
/// on cache miss while reading and decoding on `cx.background_executor()`,
/// then refreshes windows upon completion.
pub fn get_workspace_image(
    source: &WorkspaceMediaSource,
    rel_path: &str,
    cx: &App,
) -> MediaLoadState {
    let cache_key = format!("{}\0{rel_path}", source.cache_key());
    let cache = workspace_media_cache();
    {
        let Ok(mut guard) = cache.lock() else {
            return MediaLoadState::Missing;
        };
        if let Some(state) = guard.get(&cache_key) {
            return state.clone().into_public();
        }
        let _ = guard.insert(cache_key.clone(), CachedLoadState::Pending, 64);
    }

    let loader = source.loader.clone();
    let rel_owned = rel_path.to_owned();
    let key_for_task = cache_key;
    cx.spawn(async move |cx| {
        let decoded = cx
            .background_executor()
            .spawn(async move {
                let bytes = (loader)(&rel_owned)?;
                decode_cached_image(&rel_owned, &bytes)
            })
            .await;

        let next_state = match decoded {
            Some(img) => CachedLoadState::Ready(img),
            None => CachedLoadState::Missing,
        };
        let resident = next_state.resident_bytes();
        let evicted = if let Ok(mut guard) = workspace_media_cache().lock() {
            guard.insert(key_for_task, next_state, resident)
        } else {
            Vec::new()
        };
        cx.update(|cx| {
            for state in evicted {
                if let Some(img) = state.into_render_image() {
                    cx.drop_image(img, None);
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();

    MediaLoadState::Pending
}

fn workspace_media_cache() -> &'static Mutex<ByteBudgetLru<String, CachedLoadState>> {
    static CACHE: OnceLock<Mutex<ByteBudgetLru<String, CachedLoadState>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(ByteBudgetLru::new(
            MAX_WORKSPACE_CACHE_ENTRIES,
            MAX_WORKSPACE_CACHE_BYTES,
        ))
    })
}

fn workspace_text_cache() -> &'static Mutex<ByteBudgetLru<String, TextLoadState>> {
    static CACHE: OnceLock<Mutex<ByteBudgetLru<String, TextLoadState>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(ByteBudgetLru::new(
            MAX_WORKSPACE_TEXT_CACHE_ENTRIES,
            MAX_WORKSPACE_TEXT_CACHE_BYTES,
        ))
    })
}

fn inline_media_cache() -> &'static Mutex<ByteBudgetLru<String, Option<CachedImage>>> {
    static CACHE: OnceLock<Mutex<ByteBudgetLru<String, Option<CachedImage>>>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(ByteBudgetLru::new(
            MAX_INLINE_CACHE_ENTRIES,
            MAX_INLINE_CACHE_BYTES,
        ))
    })
}

/// Pictures the inline cache let go of. GPUI keeps a painted picture in the
/// atlas until `drop_image`, so they wait here for [`release_media`].
static RELEASED: Mutex<Vec<Arc<RenderImage>>> = Mutex::new(Vec::new());

fn let_go(gone: impl IntoIterator<Item = Option<CachedImage>>) {
    let images: Vec<_> = gone.into_iter().flatten().map(|img| img.image).collect();
    if !images.is_empty()
        && let Ok(mut released) = RELEASED.lock()
    {
        released.extend(images);
    }
}

/// Hands a picture shown from a replaced source back to GPUI later.
pub fn let_go_source(source: Option<ImageSource>) {
    if let Some(ImageSource::Render(image)) = source
        && let Ok(mut released) = RELEASED.lock()
    {
        released.push(image);
    }
}

/// Hands the pictures the inline caches let go of back to GPUI, in every
/// window (`window` is the one being drawn, which GPUI keeps out of its list).
pub fn release_media(window: &mut Window, cx: &mut App) {
    let released = match RELEASED.lock() {
        Ok(mut released) if !released.is_empty() => std::mem::take(&mut *released),
        _ => return,
    };
    for image in released {
        cx.drop_image(image, Some(&mut *window));
    }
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
    fn decode_image_bytes_decodes_png_and_svg_and_rejects_unknown() {
        let png = sample_png_bytes();
        assert!(decode_image_bytes("shot.png", &png).is_some());
        assert!(decode_image_bytes("image/png", &png).is_some());

        let svg = sample_svg_bytes();
        assert!(decode_image_bytes("diagram.svg", &svg).is_some());
        assert!(decode_image_bytes("image/svg+xml", &svg).is_some());

        assert!(decode_image_bytes("empty.png", &[]).is_none());
        assert!(decode_image_bytes("unknown.bin", b"not an image").is_none());
    }

    #[test]
    fn decode_activity_media_decodes_base64_and_data_uri() {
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
    fn decode_image_bytes_decodes_multiframe_gif_via_unified_pipeline() {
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
        let decoded = decode_cached_image("anim.gif", &raw).expect("gif decodes");
        assert_eq!(decoded.image.frame_count(), 2);
        assert_eq!(decoded.bytes, 2 * 4 * 4 * 4);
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
