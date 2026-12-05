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
use crate::agent::contract::dto::ActivityMedia;
use crate::workspace::Workspace;
use base64::Engine as _;
use gpui::{App, Image, ImageFormat, ImageSource, RenderImage};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Maximum single image byte budget fetched across Channel 2 (10 MiB).
pub const MAX_CHAT_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
/// Maximum HTML artifact source fetched across Channel 2 for Chat snapshot cards (256 KiB).
pub const MAX_CHAT_HTML_BYTES: usize = 256 * 1024;
const MAX_WORKSPACE_CACHE_ENTRIES: usize = 128;
const MAX_WORKSPACE_TEXT_CACHE_ENTRIES: usize = 64;
const MAX_INLINE_CACHE_ENTRIES: usize = 64;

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

/// Thread-safe decoded image stored in the bounded LRU caches and returned
/// across `cx.background_executor()`, converted cheaply to [`ImageSource`] on
/// the UI thread.
#[derive(Clone)]
enum CachedImage {
    Encoded(Arc<Image>),
    Rendered(Arc<RenderImage>),
}

impl CachedImage {
    fn to_image_source(&self) -> ImageSource {
        match self {
            Self::Encoded(img) => ImageSource::from(img.clone()),
            Self::Rendered(img) => ImageSource::Render(img.clone()),
        }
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
    if path.is_absolute() {
        let root = workspace_root?;
        if let Ok(stripped) = path.strip_prefix(root) {
            return Some(stripped.to_string_lossy().replace('\\', "/"));
        }
        // Handle symlink-normalized roots on macOS (`/var` vs `/private/var`).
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
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg"
    )
}

pub(crate) fn is_renderable_html_ext(ext: &str) -> bool {
    matches!(ext, "html" | "htm")
}

/// Decodes raw image bytes into a GPUI [`ImageSource`], handling both raster
/// formats (`png`, `jpeg`, `gif`, `webp`, `bmp`, `ico`, `tiff`) and vector SVG
/// (rasterized at 2x scale via `platform::svg`).
#[allow(dead_code)]
pub fn decode_image_bytes(hint: &str, bytes: &[u8]) -> Option<ImageSource> {
    decode_cached_image(hint, bytes).map(|img| img.to_image_source())
}

fn decode_cached_image(hint: &str, bytes: &[u8]) -> Option<CachedImage> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_CHAT_IMAGE_BYTES {
        return None;
    }
    let format = detect_image_format(hint, bytes)?;
    if format == ImageFormat::Svg {
        let raster = crate::platform::svg::rasterize_svg(bytes, 2.0).ok()?;
        let buf = image::RgbaImage::from_raw(
            raster.pixel_width,
            raster.pixel_height,
            raster.bgra,
        )?;
        return Some(CachedImage::Rendered(Arc::new(RenderImage::new(vec![
            image::Frame::new(buf),
        ]))));
    }
    Some(CachedImage::Encoded(Arc::new(Image::from_bytes(
        format,
        bytes.to_vec(),
    ))))
}

fn detect_image_format(hint: &str, bytes: &[u8]) -> Option<ImageFormat> {
    // 1. Magic byte sniffing takes precedence for raster formats so misnamed
    //    files or generic hints still decode safely.
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(ImageFormat::Png);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(ImageFormat::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(ImageFormat::Gif);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(ImageFormat::Webp);
    }
    if bytes.starts_with(b"BM") {
        return Some(ImageFormat::Bmp);
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some(ImageFormat::Ico);
    }

    // 2. Hint-based detection (MIME type or filename extension).
    let lower = hint.trim().to_ascii_lowercase();
    if lower == "image/svg+xml" || lower.ends_with(".svg") || looks_like_svg(bytes) {
        return Some(ImageFormat::Svg);
    }
    match lower.as_str() {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" | "image/jpg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::Webp),
        "image/bmp" => Some(ImageFormat::Bmp),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some(ImageFormat::Ico),
        "image/tiff" => Some(ImageFormat::Tiff),
        _ => match extension_lower(&lower).as_deref() {
            Some("png") => Some(ImageFormat::Png),
            Some("jpg" | "jpeg") => Some(ImageFormat::Jpeg),
            Some("gif") => Some(ImageFormat::Gif),
            Some("webp") => Some(ImageFormat::Webp),
            Some("bmp") => Some(ImageFormat::Bmp),
            Some("ico") => Some(ImageFormat::Ico),
            Some("tif" | "tiff") => Some(ImageFormat::Tiff),
            _ => None,
        },
    }
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let prefix = std::str::from_utf8(&bytes[..bytes.len().min(512)]).unwrap_or("");
    let trimmed = prefix.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with("<svg")
        || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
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
        return hit.map(|img| img.to_image_source());
    }

    let compact: String = raw.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .ok()
        .and_then(|bytes| decode_cached_image(&media.mime_type, &bytes));

    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, decoded.clone());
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
        return hit.map(|img| img.to_image_source());
    }

    let decoded = decode_cached_image("image/svg+xml", trimmed.as_bytes());
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, decoded.clone());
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
    let ext = match detect_image_format(&media.mime_type, &bytes)? {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Ico => "ico",
        ImageFormat::Svg => "svg",
        ImageFormat::Tiff => "tiff",
        _ => return None,
    };
    Some((ext, bytes))
}

/// Materializes an unsaved inline artifact (`html`, `svg`, or inline image
/// bytes) into a deterministic content-hashed temporary file so clicking
/// "Open" launches our full interactive `HtmlViewer` / `ImageViewer` without
/// polluting the user's git working tree.
pub fn materialize_inline_preview_file(extension: &str, bytes: &[u8]) -> Option<PathBuf> {
    let ext = extension.trim().trim_start_matches('.').to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "html" | "htm" | "svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tiff"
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
            return state;
        }
        guard.insert(cache_key.clone(), TextLoadState::Pending);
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

        let next_state = match loaded {
            Some(text) => TextLoadState::Ready(text),
            None => TextLoadState::Missing,
        };
        if let Ok(mut guard) = workspace_text_cache().lock() {
            guard.insert(key_for_task, next_state);
        }
        let _ = cx.update(|cx| cx.refresh_windows());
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
            return state.into_public();
        }
        guard.insert(cache_key.clone(), CachedLoadState::Pending);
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
        if let Ok(mut guard) = workspace_media_cache().lock() {
            guard.insert(key_for_task, next_state);
        }
        let _ = cx.update(|cx| cx.refresh_windows());
    })
    .detach();

    MediaLoadState::Pending
}

/// Simple bounded LRU cache keyed by `String`.
struct BoundedLru<V: Clone> {
    capacity: usize,
    map: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V: Clone> BoundedLru<V> {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&mut self, key: &str) -> Option<V> {
        let value = self.map.get(key).cloned()?;
        self.touch(key);
        Some(value)
    }

    fn insert(&mut self, key: String, value: V) {
        if self.map.contains_key(&key) {
            self.map.insert(key.clone(), value);
            self.touch(&key);
            return;
        }
        while self.map.len() >= self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.to_owned());
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map.len()
    }
}

fn workspace_media_cache() -> &'static Mutex<BoundedLru<CachedLoadState>> {
    static CACHE: OnceLock<Mutex<BoundedLru<CachedLoadState>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedLru::new(MAX_WORKSPACE_CACHE_ENTRIES)))
}

fn workspace_text_cache() -> &'static Mutex<BoundedLru<TextLoadState>> {
    static CACHE: OnceLock<Mutex<BoundedLru<TextLoadState>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedLru::new(MAX_WORKSPACE_TEXT_CACHE_ENTRIES)))
}

fn inline_media_cache() -> &'static Mutex<BoundedLru<Option<CachedImage>>> {
    static CACHE: OnceLock<Mutex<BoundedLru<Option<CachedImage>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(BoundedLru::new(MAX_INLINE_CACHE_ENTRIES)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample_png_bytes() -> Vec<u8> {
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
        let mut cache = BoundedLru::new(3);
        cache.insert("a".into(), 1);
        cache.insert("b".into(), 2);
        cache.insert("c".into(), 3);
        // Touch `a` so `b` becomes least-recently-used.
        assert_eq!(cache.get("a"), Some(1));
        cache.insert("d".into(), 4);

        assert_eq!(cache.len(), 3);
        assert_eq!(cache.get("b"), None);
        assert_eq!(cache.get("a"), Some(1));
        assert_eq!(cache.get("c"), Some(3));
        assert_eq!(cache.get("d"), Some(4));
    }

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
