//! Sandboxed offscreen HTML snapshot service for Chat Artifact Preview Cards.
//!
//! Keeps Mermaid/KaTeX's ultra-strict host ([`super`]) completely untouched and
//! runs untrusted HTML inside a dedicated per-window hidden [`WebHost`] with
//! two-layer isolation:
//! 1. Outer host page (`puppyone-preview://`): runs only a static harness script
//!    (`script-src puppyone-preview:; connect-src 'none'`).
//! 2. Inner `<iframe sandbox="allow-scripts" referrerpolicy="no-referrer" srcdoc="...">`:
//!    opaque null origin (no `allow-same-origin` — cannot reach `parent`, `ipc`,
//!    cookies, storage, or local files) plus an injected strict CSP header
//!    blocking all `http:` / `https:` / `file:` / `connect-src` requests.
use crate::platform::webview::{Content, Entry, Ipc};
use crate::web_host::WebHost;
use gpui::{App, ImageFormat, RenderImage, SharedString, Window, WindowId};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    hash::{Hash, Hasher},
    sync::Arc,
    time::{Duration, Instant},
};

/// Maximum HTML source bytes accepted for offscreen snapshotting (256 KiB).
pub const MAX_HTML_SOURCE_BYTES: usize = 256 * 1024;
const RENDER_TIMEOUT: Duration = Duration::from_secs(12);
const UNAVAILABLE_COOLDOWN: Duration = Duration::from_secs(2);
const MAX_ENTRIES: usize = 48;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_EDGE: f32 = 2048.;

/// Outer hidden page CSP: allows only our bundled harness script and the
/// inherited `about:srcdoc` sandboxed iframe directives (inline script/style,
/// data/blob images & fonts) while blocking every network & local-file escape.
pub const OUTER_POLICY: &str = "default-src 'none'; script-src 'unsafe-inline' puppyone-preview:; \
     style-src 'unsafe-inline' data:; frame-src 'self' data: blob: about:; img-src data: blob:; \
     font-src data:; media-src 'none'; connect-src 'none'; object-src 'none'; base-uri 'none'; \
     form-action 'none'";

/// Inner `<iframe sandbox="allow-scripts">` CSP injected into every `srcdoc`:
/// permits inline CSS/SVG/Canvas/data-URI images while forbidding every
/// network/local-file/parent-frame escape.
pub const INNER_SANDBOX_CSP: &str = "default-src 'none'; script-src 'unsafe-inline'; \
     style-src 'unsafe-inline' data:; img-src data: blob:; font-src data:; \
     media-src 'none'; connect-src 'none'; object-src 'none'; frame-src 'none'; \
     base-uri 'none'; form-action 'none'";

const HARNESS_SCRIPT: &[u8] = br#"(() => {
  const frame = document.getElementById("frame");
  const reply = (msg) => window.ipc && window.ipc.postMessage(JSON.stringify(msg));
  let activeToken = 0;

  window.__puppyoneHtmlSnapshot = (job) => {
    const token = ++activeToken;
    try {
      const w = Math.max(120, Math.min(2048, Math.round(job.width || 800)));
      const h = Math.max(80, Math.min(2048, Math.round(job.height || 500)));
      document.body.style.background = job.background || "transparent";
      frame.style.width = w + "px";
      frame.style.height = h + "px";

      let settled = false;
      const finishLoaded = () => {
        if (settled || token !== activeToken) return;
        settled = true;
        // Hidden pages get no rAF ticks; wait briefly so inline DOMContentLoaded /
        // Canvas scripts and iframe compositor layers commit before snapshot capture.
        setTimeout(() => {
          if (token !== activeToken) return;
          void frame.getBoundingClientRect();
          reply({ id: job.id, ok: true, width: w, height: h });
        }, 150);
      };
      const failLoad = (message) => {
        if (settled || token !== activeToken) return;
        settled = true;
        reply({ id: job.id, ok: false, error: message });
      };

      frame.onload = null;
      frame.onerror = null;
      frame.setAttribute("sandbox", "allow-scripts");
      frame.setAttribute("referrerpolicy", "no-referrer");
      frame.onload = finishLoaded;
      frame.onerror = () => failLoad("Unable to load HTML preview.");
      frame.srcdoc = job.srcdoc;
      setTimeout(() => failLoad("HTML preview timed out."), 4000);
    } catch (err) {
      reply({
        id: job.id,
        ok: false,
        error: err instanceof Error ? err.message.slice(0, 256) : "Unable to render HTML.",
      });
    }
  };

  reply({ ready: true });
})();"#;

/// Input request for one sandboxed HTML preview snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct HtmlSnapshotRequest {
    pub source: String,
    pub background: String,
    pub text_color: String,
    pub dark: bool,
    /// Virtual viewport width in logical CSS pixels (e.g. 800px for crisp layout).
    pub viewport_width: f32,
    /// Virtual viewport height in logical CSS pixels (e.g. 500px for 16:10 card).
    pub viewport_height: f32,
    /// Snapshot output scale relative to viewport width (e.g. 1.0 or 1.5).
    pub scale: f32,
}

#[derive(Clone)]
pub struct RenderedHtml {
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone)]
pub enum HtmlSnapshotState {
    Pending,
    Ready(RenderedHtml),
    Failed(SharedString),
    Unavailable,
}

/// Extracts a concise human-readable title from `<title>...</title>` or the
/// first `<h1>...</h1>` heading in `raw_html`.
pub fn extract_html_title(raw_html: &str) -> Option<String> {
    extract_tag_text(raw_html, "title").or_else(|| extract_tag_text(raw_html, "h1"))
}

fn extract_tag_text(html: &str, tag: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open_needle = format!("<{tag}");
    let start_idx = lower.find(&open_needle)?;
    let after_open = html[start_idx..].find('>')?;
    let content_start = start_idx + after_open + 1;
    let close_needle = format!("</{tag}");
    let close_rel = lower[content_start..].find(&close_needle)?;
    let inner = &html[content_start..content_start + close_rel];
    // Strip any nested tags inside `<h1><span>...</span></h1>`.
    let mut plain = String::with_capacity(inner.len());
    let mut in_tag = false;
    for ch in inner.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => plain.push(ch),
            _ => {}
        }
    }
    let normalized = plain
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if normalized.is_empty() {
        None
    } else {
        Some(normalized.chars().take(64).collect())
    }
}

/// Sanitizes `raw_html` (stripping `<base>` and `<meta http-equiv="refresh">`)
/// and prepends [`INNER_SANDBOX_CSP`] plus zero-specificity `:where(html,body)`
/// theme defaults so both full HTML documents and bare snippets render cleanly.
pub fn build_sandboxed_snapshot_document(
    raw_html: &str,
    dark: bool,
    background: &str,
    text_color: &str,
) -> String {
    let stripped = strip_unsafe_head_directives(raw_html);
    let scheme = if dark { "dark" } else { "light" };
    let head_prefix = format!(
        "<meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{INNER_SANDBOX_CSP}\">\
         <style data-puppyone-snapshot-base>\
         :where(html,body){{margin:0;padding:0;box-sizing:border-box;color-scheme:{scheme};\
         background:{background};color:{text_color};\
         font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;}}\
         :where(body){{overflow:hidden;}}\
         </style>"
    );

    let lower = stripped.to_ascii_lowercase();
    if let Some(head_pos) = find_tag_end(&lower, "<head") {
        format!(
            "{}{head_prefix}{}",
            &stripped[..head_pos],
            &stripped[head_pos..]
        )
    } else if let Some(html_pos) = find_tag_end(&lower, "<html") {
        format!(
            "{}<head>{head_prefix}</head>{}",
            &stripped[..html_pos],
            &stripped[html_pos..]
        )
    } else {
        format!(
            "<!doctype html><html><head>{head_prefix}</head>\
             <body style=\"padding:16px\">{stripped}</body></html>"
        )
    }
}

fn find_tag_end(lower: &str, open_prefix: &str) -> Option<usize> {
    let mut offset = 0;
    while let Some(rel) = lower[offset..].find(open_prefix) {
        let start = offset + rel;
        let after = start + open_prefix.len();
        let next_ok = lower.as_bytes().get(after).is_some_and(|b| {
            b.is_ascii_whitespace() || *b == b'>' || *b == b'/'
        });
        if next_ok && let Some(close_rel) = lower[after..].find('>') {
            return Some(after + close_rel + 1);
        }
        offset = after;
    }
    None
}

fn strip_unsafe_head_directives(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tag = &rest[at..];
        if let Some(end) = tag.find('>') {
            let full = &tag[..=end];
            let lower = full.to_ascii_lowercase();
            let is_base = lower.starts_with("<base ") || lower == "<base>" || lower.starts_with("<base/");
            let is_refresh = lower.starts_with("<meta")
                && lower.contains("http-equiv")
                && lower.contains("refresh");
            let is_csp_override = lower.starts_with("<meta")
                && lower.contains("content-security-policy");
            if !(is_base || is_refresh || is_csp_override) {
                out.push_str(full);
            }
            rest = &tag[end + 1..];
        } else {
            out.push_str(tag);
            break;
        }
    }
    out.push_str(rest);
    out
}

struct Job {
    id: u64,
    key: u64,
    payload: String,
    viewport_width: f32,
    viewport_height: f32,
    scale: f32,
}

struct Host {
    view: WebHost,
    ready: bool,
    queue: VecDeque<Job>,
    busy: Option<Job>,
}

struct Cached {
    state: HtmlSnapshotState,
    used: u64,
    bytes: usize,
}

#[derive(Default)]
struct Service {
    cache: HashMap<u64, Cached>,
    clock: u64,
    next_id: u64,
    hosts: HashMap<WindowId, Host>,
    cooldowns: HashMap<(WindowId, u64), Instant>,
    /// Drawings let go of by the cache, handed back to GPUI by `release_drawn`.
    released: Vec<Arc<RenderImage>>,
}

impl Service {
    fn lookup_cached(&mut self, key: u64) -> Option<HtmlSnapshotState> {
        self.clock += 1;
        let clock = self.clock;
        let entry = self.cache.get_mut(&key)?;
        if !matches!(entry.state, HtmlSnapshotState::Pending) {
            entry.used = clock;
        }
        Some(entry.state.clone())
    }

    fn in_cooldown(&mut self, window_id: WindowId, key: u64) -> bool {
        self.cooldowns
            .retain(|_, until| until.saturating_duration_since(Instant::now()) > Duration::ZERO);
        self.cooldowns.contains_key(&(window_id, key))
    }

    fn has_in_flight(&self, key: u64) -> bool {
        self.hosts.values().any(|h| {
            h.busy.as_ref().is_some_and(|b| b.key == key)
                || h.queue.iter().any(|j| j.key == key)
        })
    }

    fn settle_key(&mut self, key: u64, state: HtmlSnapshotState, bytes: usize) {
        if matches!(state, HtmlSnapshotState::Unavailable) {
            let gone = self.cache.remove(&key);
            self.let_go(gone);
            return;
        }
        self.clock += 1;
        let used = self.clock;
        let replaced = self.cache.insert(key, Cached { state, used, bytes });
        self.let_go(replaced);
        while self.cache.len() > MAX_ENTRIES
            || self.cache.values().map(|c| c.bytes).sum::<usize>() > MAX_BYTES
        {
            let Some(oldest) = self
                .cache
                .iter()
                .filter(|(_, c)| !matches!(c.state, HtmlSnapshotState::Pending))
                .min_by_key(|(_, c)| c.used)
                .map(|(k, _)| *k)
            else {
                break;
            };
            let gone = self.cache.remove(&oldest);
            self.let_go(gone);
        }
    }

    /// GPUI keeps a painted drawing in the atlas until `drop_image`, so one
    /// the cache lets go of waits here to be handed back.
    fn let_go(&mut self, gone: Option<Cached>) {
        if let Some(Cached {
            state: HtmlSnapshotState::Ready(drawn),
            ..
        }) = gone
        {
            self.released.push(drawn.image);
        }
    }
}

thread_local! {
    static SERVICE: RefCell<Service> = RefCell::new(Service::default());
}

/// Hands the drawings the cache let go of back to GPUI, in every window
/// (`window` is the one being drawn, which GPUI keeps out of its list).
fn release_drawn(mut window: Option<&mut Window>, cx: &mut App) {
    let released = SERVICE.with(|s| std::mem::take(&mut s.borrow_mut().released));
    for image in released {
        cx.drop_image(image, window.as_deref_mut());
    }
}

#[derive(serde::Deserialize)]
struct Reply {
    #[serde(default)]
    ready: bool,
    #[serde(default)]
    id: u64,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    width: f32,
    #[serde(default)]
    height: f32,
    #[serde(default)]
    error: String,
}

pub fn cache_key(request: &HtmlSnapshotRequest) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (
        "html-snapshot",
        &request.source,
        &request.background,
        &request.text_color,
        request.dark,
        request.viewport_width.to_bits(),
        request.viewport_height.to_bits(),
        request.scale.to_bits(),
    )
        .hash(&mut hasher);
    hasher.finish()
}

fn outer_page() -> String {
    "<!doctype html><html><head><meta charset=\"utf-8\">\
     <style>html,body{margin:0;padding:0;overflow:hidden}\
     #frame{display:block;border:0;margin:0;padding:0;overflow:hidden}</style>\
     </head><body>\
     <iframe id=\"frame\" sandbox=\"allow-scripts\" referrerpolicy=\"no-referrer\"></iframe>\
     <script src=\"__assets__/html-snapshot.js\"></script>\
     </body></html>"
        .into()
}

fn job_payload(id: u64, request: &HtmlSnapshotRequest) -> String {
    let srcdoc = build_sandboxed_snapshot_document(
        &request.source,
        request.dark,
        &request.background,
        &request.text_color,
    );
    serde_json::json!({
        "id": id,
        "width": request.viewport_width.clamp(120., MAX_EDGE),
        "height": request.viewport_height.clamp(80., MAX_EDGE),
        "background": request.background,
        "srcdoc": srcdoc,
    })
    .to_string()
}

/// Returns the cached snapshot for `request`, lazily scheduling an offscreen
/// sandboxed WebView snapshot on first sight and refreshing windows when ready.
pub fn get(request: &HtmlSnapshotRequest, window: &mut Window, cx: &mut App) -> HtmlSnapshotState {
    release_drawn(Some(&mut *window), cx);
    let key = cache_key(request);
    let window_id = window.window_handle().window_id();
    let cached = SERVICE.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(state) = s.lookup_cached(key) {
            if matches!(state, HtmlSnapshotState::Pending) && !s.has_in_flight(key) {
                s.cache.remove(&key);
            } else {
                return Some(state);
            }
        }
        if s.in_cooldown(window_id, key) {
            return Some(HtmlSnapshotState::Unavailable);
        }
        None
    });
    if let Some(state) = cached {
        return state;
    }
    if request.source.len() > MAX_HTML_SOURCE_BYTES {
        let failed = HtmlSnapshotState::Failed("HTML exceeds preview byte limit.".into());
        SERVICE.with(|s| s.borrow_mut().settle_key(key, failed.clone(), 0));
        return failed;
    }
    let needs_host = SERVICE.with(|s| !s.borrow().hosts.contains_key(&window_id));
    if needs_host && !open_host(window, cx) {
        return HtmlSnapshotState::Unavailable;
    }
    SERVICE.with(|s| {
        let mut s = s.borrow_mut();
        let already_queued = s.has_in_flight(key);
        s.cache.entry(key).or_insert(Cached {
            state: HtmlSnapshotState::Pending,
            used: u64::MAX,
            bytes: 0,
        });
        if !already_queued {
            s.next_id += 1;
            let id = s.next_id;
            if let Some(host) = s.hosts.get_mut(&window_id) {
                host.queue.push_back(Job {
                    id,
                    key,
                    payload: job_payload(id, request),
                    viewport_width: request.viewport_width.clamp(120., MAX_EDGE),
                    viewport_height: request.viewport_height.clamp(80., MAX_EDGE),
                    scale: request.scale.clamp(0.5, 2.0),
                });
            }
        }
    });
    pump(window_id, cx);
    HtmlSnapshotState::Pending
}

fn open_host(window: &mut Window, cx: &mut App) -> bool {
    let (tx, rx) = async_channel::unbounded::<String>();
    let content = Content {
        root: None,
        source: None,
        entry: Entry::Html(outer_page()),
        max_bytes: 2 * 1024 * 1024,
        assets: vec![("html-snapshot.js", HARNESS_SCRIPT)],
        ipc: Some(Ipc(tx)),
        policy: Some(OUTER_POLICY),
        frames: None,
        disk_assets: None,
        locked: true,
    };
    let Ok(view) = WebHost::new(window, content, false) else {
        return false;
    };
    let window_id = window.window_handle().window_id();
    let live: Vec<WindowId> = cx.windows().iter().map(|w| w.window_id()).collect();
    SERVICE.with(|s| {
        let mut s = s.borrow_mut();
        s.hosts.retain(|id, _| live.contains(id));
        s.hosts.insert(
            window_id,
            Host {
                view,
                ready: false,
                queue: VecDeque::new(),
                busy: None,
            },
        );
    });
    cx.spawn(async move |cx| {
        while let Ok(message) = rx.recv().await {
            let Ok(reply) = serde_json::from_str::<Reply>(&message) else {
                continue;
            };
            cx.update(|cx| answered(window_id, reply, cx));
        }
    })
    .detach();
    true
}

fn pump(window_id: WindowId, cx: &mut App) {
    let started = SERVICE.with(|s| {
        let mut s = s.borrow_mut();
        let Service { cache, hosts, .. } = &mut *s;
        let host = hosts.get_mut(&window_id)?;
        if host.busy.is_some() || !host.ready {
            return None;
        }
        let job = loop {
            let candidate = host.queue.pop_front()?;
            if matches!(
                cache.get(&candidate.key).map(|c| &c.state),
                Some(HtmlSnapshotState::Pending)
            ) {
                break candidate;
            }
        };
        // Resize the hidden WebView to the requested virtual viewport BEFORE
        // loading `srcdoc` so responsive CSS (`100vw`, media queries) and Canvas
        // scripts measure and paint against the real viewport dimensions.
        host.view
            .resize_hidden(job.viewport_width, job.viewport_height);
        host.view.evaluate(&format!(
            "window.__puppyoneHtmlSnapshot&&window.__puppyoneHtmlSnapshot({})",
            job.payload
        ));
        let id = job.id;
        host.busy = Some(job);
        Some(id)
    });
    let Some(id) = started else {
        return;
    };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(RENDER_TIMEOUT).await;
        cx.update(|cx| timed_out(window_id, id, cx));
    })
    .detach();
}

fn timed_out(window_id: WindowId, id: u64, cx: &mut App) {
    let stale = SERVICE.with(|s| {
        let mut s = s.borrow_mut();
        let busy = s.hosts.get(&window_id)?.busy.as_ref()?.id;
        (busy == id).then(|| s.hosts.remove(&window_id)).flatten()
    });
    let Some(host) = stale else {
        return;
    };
    SERVICE.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(job) = &host.busy {
            s.settle_key(job.key, HtmlSnapshotState::Unavailable, 0);
            s.cooldowns
                .insert((window_id, job.key), Instant::now() + UNAVAILABLE_COOLDOWN);
        }
        for job in &host.queue {
            if !s.has_in_flight(job.key) {
                s.cache.remove(&job.key);
            }
        }
    });
    drop(host);
    cx.refresh_windows();
}

fn answered(window_id: WindowId, reply: Reply, cx: &mut App) {
    if reply.ready {
        SERVICE.with(|s| {
            if let Some(host) = s.borrow_mut().hosts.get_mut(&window_id) {
                host.ready = true;
            }
        });
        pump(window_id, cx);
        return;
    }
    let busy = SERVICE.with(|s| {
        let s = s.borrow();
        let host = s.hosts.get(&window_id)?;
        let job = host.busy.as_ref()?;
        (job.id == reply.id).then_some((job.key, job.scale))
    });
    let Some((key, scale)) = busy else {
        return;
    };
    if !reply.ok || reply.width <= 0. || reply.height <= 0. {
        let error = if reply.error.is_empty() {
            "Unable to render HTML preview.".to_owned()
        } else {
            reply.error
        };
        finish(window_id, key, HtmlSnapshotState::Failed(error.into()), 0, cx);
        return;
    }
    let (width, height) = (reply.width.min(MAX_EDGE), reply.height.min(MAX_EDGE));
    let (tx, rx) = async_channel::bounded::<Option<Vec<u8>>>(1);
    SERVICE.with(|s| {
        let s = s.borrow();
        if let Some(host) = s.hosts.get(&window_id) {
            host.view.resize_hidden(width, height);
            host.view
                .snapshot((0., 0., width, height), width * scale, move |png| {
                    let _ = tx.try_send(png);
                });
        }
    });
    let svg = cx.svg_renderer();
    cx.spawn(async move |cx| {
        let png = rx.recv().await.ok().flatten();
        let decoded = cx
            .background_executor()
            .spawn(async move {
                let png = png?;
                gpui::Image::from_bytes(ImageFormat::Png, png)
                    .to_image_data(svg)
                    .ok()
            })
            .await;
        cx.update(|cx| {
            let state = match decoded {
                Some(image) => {
                    let size = image.size(0);
                    let bytes = size.width.0 as usize * size.height.0 as usize * 4;
                    finish(
                        window_id,
                        key,
                        HtmlSnapshotState::Ready(RenderedHtml {
                            image,
                            width,
                            height,
                        }),
                        bytes,
                        cx,
                    );
                    return;
                }
                None => HtmlSnapshotState::Unavailable,
            };
            SERVICE.with(|s| {
                s.borrow_mut()
                    .cooldowns
                    .insert((window_id, key), Instant::now() + UNAVAILABLE_COOLDOWN);
            });
            finish(window_id, key, state, 0, cx);
        });
    })
    .detach();
}

fn finish(
    window_id: WindowId,
    key: u64,
    state: HtmlSnapshotState,
    bytes: usize,
    cx: &mut App,
) {
    SERVICE.with(|s| {
        let mut s = s.borrow_mut();
        s.settle_key(key, state, bytes);
        if let Some(host) = s.hosts.get_mut(&window_id) {
            host.busy = None;
        }
    });
    release_drawn(None, cx);
    cx.refresh_windows();
    pump(window_id, cx);
}

#[doc(hidden)]
pub fn seed_ready_for_tests(request: &HtmlSnapshotRequest, rendered: RenderedHtml) {
    let k = cache_key(request);
    let size = rendered.image.size(0);
    let bytes = (size.width.0.max(1) as usize) * (size.height.0.max(1) as usize) * 4;
    SERVICE.with(|s| {
        s.borrow_mut()
            .settle_key(k, HtmlSnapshotState::Ready(rendered), bytes);
    });
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn sample_colors(dark: bool) -> (String, String) {
        let t = crate::file_bench::tokens::Tokens::get(dark, Default::default());
        (
            super::super::hex(t.color("--po-md-mermaid-background")),
            super::super::hex(t.color("--po-md-mermaid-text")),
        )
    }

    #[test]
    fn sandboxed_snapshot_document_strips_unsafe_directives_and_injects_strict_csp() {
        let (bg, fg) = sample_colors(true);
        let raw = r#"<!doctype html>
<html>
  <head>
    <base href="http://127.0.0.1:8080/">
    <meta http-equiv="refresh" content="0;url=https://evil.example/">
    <meta http-equiv="Content-Security-Policy" content="default-src *">
    <title>Revenue Dashboard</title>
  </head>
  <body><h1>Q4 KPI</h1></body>
</html>"#;

        let doc = build_sandboxed_snapshot_document(raw, true, &bg, &fg);
        assert!(!doc.contains("http://127.0.0.1"), "base tag stripped");
        assert!(!doc.contains("evil.example"), "meta refresh stripped");
        assert!(!doc.contains("default-src *"), "author CSP override stripped");
        assert!(doc.contains(INNER_SANDBOX_CSP), "strict CSP injected");
        assert!(doc.contains("color-scheme:dark"), "dark mode injected");
        assert!(doc.contains("<h1>Q4 KPI</h1>"), "body preserved");

        // Outer page iframe MUST be opaque-origin (no allow-same-origin) and zero network.
        let page = outer_page();
        assert!(page.contains("sandbox=\"allow-scripts\""));
        assert!(!page.contains("allow-same-origin"));
        for blocked in ["http:", "https:", "file:"] {
            assert!(!OUTER_POLICY.contains(blocked), "outer blocks {blocked}");
            assert!(
                !INNER_SANDBOX_CSP.contains(blocked),
                "inner blocks {blocked}"
            );
        }
        assert!(OUTER_POLICY.contains("connect-src 'none'"));
        assert!(INNER_SANDBOX_CSP.contains("connect-src 'none'"));
        // WebKit inherits parent CSP onto `about:srcdoc` iframes; outer policy must
        // allow inherited inline scripts, data fonts, blob images, and `about:` frames
        // while keeping zero network access.
        assert!(OUTER_POLICY.contains("script-src 'unsafe-inline' puppyone-preview:"));
        assert!(OUTER_POLICY.contains("frame-src 'self' data: blob: about:"));
        assert!(OUTER_POLICY.contains("img-src data: blob:"));
        assert!(OUTER_POLICY.contains("font-src data:"));
    }

    #[test]
    fn bare_html_fragments_wrap_cleanly_and_extract_titles() {
        let (bg, fg) = sample_colors(false);
        let fragment = "<div class=\"card\"><h1>Latency Overview</h1><p>p99 = 14ms</p></div>";
        assert_eq!(
            extract_html_title(fragment).as_deref(),
            Some("Latency Overview")
        );
        let doc = build_sandboxed_snapshot_document(fragment, false, &bg, &fg);
        assert!(doc.starts_with("<!doctype html><html><head>"));
        assert!(doc.contains(INNER_SANDBOX_CSP));
        assert!(doc.contains("p99 = 14ms"));

        let titled = "<html><head><title>Sales &amp; Growth</title></head><body><h1>Sub</h1></body></html>";
        assert_eq!(extract_html_title(titled).as_deref(), Some("Sales & Growth"));
    }

    #[test]
    fn cache_key_varies_by_source_theme_and_dimensions_and_evicts_lru() {
        let (bg, fg) = sample_colors(false);
        let base = HtmlSnapshotRequest {
            source: "<div>A</div>".into(),
            background: bg,
            text_color: fg,
            dark: false,
            viewport_width: 800.,
            viewport_height: 500.,
            scale: 1.,
        };
        assert_eq!(cache_key(&base), cache_key(&base));
        assert_ne!(
            cache_key(&base),
            cache_key(&HtmlSnapshotRequest {
                dark: true,
                ..base.clone()
            })
        );
        assert_ne!(
            cache_key(&base),
            cache_key(&HtmlSnapshotRequest {
                viewport_width: 640.,
                ..base.clone()
            })
        );

        let mut service = Service::default();
        for n in 0..(MAX_ENTRIES as u64 + 6) {
            service.settle_key(n, HtmlSnapshotState::Failed("x".into()), 0);
        }
        assert_eq!(service.cache.len(), MAX_ENTRIES);
        assert!(!service.cache.contains_key(&0));
        assert!(service.cache.contains_key(&(MAX_ENTRIES as u64 + 5)));
    }
}
