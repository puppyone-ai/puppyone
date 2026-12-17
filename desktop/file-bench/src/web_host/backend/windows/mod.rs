//! Asynchronous Windows WebView2 backend (`embedded-web-content.md`).
//!
//! Architecture:
//! - `environment`: process-wide singleton `ICoreWebView2Environment` + STA
//!   message-only dispatcher `HWND`.
//! - `capture`: native asynchronous PNG frame capture via
//!   `ICoreWebView2::CapturePreview`.
//! - `BackendHost`: two-phase `Mounting -> Ready | Failed` state machine.
//!   Never calls `webview2_com::wait_with_pump`, so creating a WebView inside
//!   GPUI's `render()` or `update()` never pumps nested Win32 messages and
//!   never re-enters GPUI's `AppCell` (`RefCell already borrowed`).
mod capture;
mod environment;

use super::{allow_navigation, prepare_protocol_response, response};
use crate::{
    platform::webview::{
        Content, Entry, LOCAL_SCHEME, PreparedContent, SCHEME, webview2_entry_url,
    },
    web_host::{compositor::LocalOcclusion, lifecycle::LifecyclePhase},
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    borrow::Cow,
    cell::RefCell,
    rc::{Rc, Weak},
};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, ExecuteScriptCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL, ICoreWebView2, ICoreWebView2_22,
        ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2Controller4,
        ICoreWebView2ControllerOptions3, ICoreWebView2Environment, ICoreWebView2Environment10,
        ICoreWebView2Settings3, ICoreWebView2Settings4, ICoreWebView2Settings5,
        ICoreWebView2Settings6, ICoreWebView2Settings9, ICoreWebView2WebResourceRequest,
    },
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, WebMessageReceivedEventHandler,
    WebResourceRequestedEventHandler, take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::HBRUSH,
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, IStream},
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GW_CHILD,
                GetWindow, HCURSOR, HICON, HWND_TOP, MoveWindow, RegisterClassExW, SW_HIDE,
                SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
                SWP_NOOWNERZORDER, SWP_NOSIZE, SetWindowPos, ShowWindow, WINDOW_EX_STYLE,
                WM_SETFOCUS, WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN,
            },
        },
    },
    core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w},
};

pub(super) const SUPPORTED: bool = true;
pub(super) const SUPPORTS_CUTOUTS: bool = false;

/// Off-screen child coordinates for hidden render-service hosts so Chromium's
/// compositor paints frames for `CapturePreview` while remaining 100% clipped
/// outside the parent window's client area.
const OFFSCREEN_ORIGIN: i32 = -16_000;

/// Minimum logical viewport dimensions for hidden off-screen render-service
/// hosts. Keeping a generous monotonic off-screen canvas avoids per-job
/// `SetBounds` shrink/grow races before `CapturePreview`, while `crop_png_bytes`
/// extracts each formula or diagram's exact logical region at native DPI.
const HIDDEN_RENDER_MIN_W: f32 = 1280.;
const HIDDEN_RENDER_MIN_H: f32 = 720.;

/// Injects `window.ipc.postMessage` (matching Wry's IPC bridge) and rewrites
/// `window.fetch` calls targeting PuppyOne's custom schemes onto the synthetic
/// `http://<scheme>.local/` hosts so shared viewer bundles work identically
/// across WKWebView and WebView2.
const WEBVIEW2_INIT_SCRIPT: &str = r#"(function(){
  if (!window.ipc) {
    Object.defineProperty(window, 'ipc', {
      value: Object.freeze({
        postMessage: function(s) {
          window.chrome.webview.postMessage(s);
        }
      })
    });
  }
  if (window.__puppyoneSchemeShim) return;
  window.__puppyoneSchemeShim = true;
  const rewrite = (u) => {
    if (typeof u !== 'string') return u;
    if (u.startsWith('puppyone-preview://local/')) {
      return 'http://puppyone-preview.local/' + u.slice('puppyone-preview://local/'.length);
    }
    if (u.startsWith('puppyone-local://local/')) {
      return 'http://puppyone-local.local/' + u.slice('puppyone-local://local/'.length);
    }
    return u;
  };
  const origFetch = window.fetch.bind(window);
  window.fetch = function(input, init) {
    if (typeof input === 'string') {
      return origFetch(rewrite(input), init);
    }
    if (input instanceof URL) {
      const next = rewrite(input.href);
      return origFetch(next === input.href ? input : next, init);
    }
    if (input && typeof input === 'object' && typeof input.url === 'string') {
      const next = rewrite(input.url);
      if (next !== input.url) {
        return origFetch(new Request(next, input), init);
      }
    }
    return origFetch(input, init);
  };
})();"#;

/// Adapts CSP scheme sources (`puppyone-preview:`, `puppyone-local:`) to
/// WebView2's exact synthetic origins without ever broadening to generic `http:`.
pub(super) fn adapt_csp_for_webview2(policy: &str) -> String {
    policy
        .replace(&format!("{SCHEME}:"), &format!("http://{SCHEME}.local"))
        .replace(
            &format!("{LOCAL_SCHEME}:"),
            &format!("http://{LOCAL_SCHEME}.local"),
        )
}

/// Rewrites entry HTML custom-scheme URLs (`<base href>`, `<script src>`,
/// `<video src>`, inline `<meta http-equiv="Content-Security-Policy">`) for
/// WebView2's `http://<scheme>.local/` custom protocol workaround.
pub(super) fn adapt_html_for_webview2(html: &str) -> String {
    let rewritten = html
        .replace(
            &format!("{SCHEME}://local/"),
            &format!("http://{SCHEME}.local/"),
        )
        .replace(
            &format!("{LOCAL_SCHEME}://local/"),
            &format!("http://{LOCAL_SCHEME}.local/"),
        );
    adapt_csp_for_webview2(&rewritten)
}

fn revert_synthetic_uri(uri: &str) -> Option<(bool, String)> {
    let preview_prefix = format!("http://{SCHEME}.local");
    let local_prefix = format!("http://{LOCAL_SCHEME}.local");
    if let Some(rest) = uri.strip_prefix(&preview_prefix) {
        let suffix = if rest.is_empty() { "/" } else { rest };
        if suffix.starts_with('/') {
            return Some((false, format!("{SCHEME}://local{suffix}")));
        }
    }
    if let Some(rest) = uri.strip_prefix(&local_prefix) {
        let suffix = if rest.is_empty() { "/" } else { rest };
        if suffix.starts_with('/') {
            return Some((true, format!("{LOCAL_SCHEME}://local{suffix}")));
        }
    }
    None
}

/// Initial WebView2 navigation URL for `entry` (`http://puppyone-preview.local/__entry__`
/// for synthetic HTML documents, or the live `http(s)://` URL directly for browser panes).
fn webview2_initial_url(entry: &Entry) -> String {
    match entry {
        Entry::Html(_) => webview2_entry_url(),
        Entry::LiveUrl(url) => url.clone(),
    }
}

fn webview2_protocol_response(
    content: &PreparedContent,
    local: bool,
    request: &wry::http::Request<Vec<u8>>,
) -> wry::http::Response<Cow<'static, [u8]>> {
    let mut reply = prepare_protocol_response(content, local, request).collect();
    if request.method() == "HEAD" {
        reply.body.clear();
    } else if !local
        && reply.status == 200
        && reply.mime.starts_with("text/html")
        && let Ok(html) = String::from_utf8(reply.body.clone())
    {
        let adapted = adapt_html_for_webview2(&html).into_bytes();
        reply.length = Some(adapted.len() as u64);
        reply.body = adapted;
    }
    let mut http_resp = response(reply, None);
    if let Some(policy) = content.policy {
        let adapted_policy = adapt_csp_for_webview2(policy);
        if let Ok(value) = wry::http::HeaderValue::from_str(&adapted_policy) {
            http_resp
                .headers_mut()
                .insert("Content-Security-Policy", value);
        }
    }
    http_resp
}

struct LiveView {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    _env: ICoreWebView2Environment,
}

struct PendingSnapshot {
    crop: Option<(f32, f32, f32, f32)>,
    viewport: Option<(f32, f32)>,
    done: Box<dyn FnOnce(Option<Vec<u8>>)>,
}

enum MountState {
    Mounting {
        scripts: Vec<String>,
        snapshots: Vec<PendingSnapshot>,
        reload: bool,
    },
    Ready(LiveView),
    Failed,
}

struct HostInner {
    hwnd: HWND,
    resources: PreparedContent,
    bounds: (f32, f32, f32, f32),
    visible: bool,
    hidden_render: bool,
    bounds_dirty: bool,
    dropped: bool,
    state: MountState,
}

pub(in crate::web_host) struct BackendHost {
    inner: Rc<RefCell<HostInner>>,
}

impl Drop for BackendHost {
    fn drop(&mut self) {
        let mut guard = self.inner.borrow_mut();
        guard.dropped = true;
        guard.resources.revoke();
        let prev = std::mem::replace(&mut guard.state, MountState::Failed);
        match prev {
            MountState::Ready(live) => {
                // SAFETY: live controller on the STA UI thread.
                unsafe {
                    let _ = live.controller.Close();
                }
            }
            MountState::Mounting { snapshots, .. } => {
                for snap in snapshots {
                    (snap.done)(None);
                }
            }
            MountState::Failed => {}
        }
        let hwnd = guard.hwnd;
        guard.hwnd = HWND::default();
        drop(guard);
        if !hwnd.0.is_null() {
            // SAFETY: container child HWND owned by this `BackendHost`.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

fn create_container_hwnd(parent: HWND) -> Result<HWND, String> {
    unsafe extern "system" fn container_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_SETFOCUS
            && let Ok(child) = unsafe { GetWindow(hwnd, GW_CHILD) }
            && !child.0.is_null()
        {
            unsafe {
                let _ = SetFocus(Some(child));
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    let class_name = w!("PuppyOneWebView2Host");
    let hinstance = unsafe { GetModuleHandleW(PCWSTR::null()).unwrap_or_default() };
    let class = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(container_wnd_proc),
        hInstance: HINSTANCE(hinstance.0),
        hIcon: HICON::default(),
        hCursor: HCURSOR::default(),
        hbrBackground: HBRUSH::default(),
        lpszMenuName: PCWSTR::null(),
        lpszClassName: class_name,
        hIconSm: HICON::default(),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassExW(&class);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            PCWSTR::null(),
            WS_CHILD | WS_CLIPCHILDREN,
            0,
            0,
            1,
            1,
            Some(parent),
            None,
            Some(hinstance.into()),
            None,
        )
    }
    .map_err(|e| format!("Failed to create WebView2 host window: {e}"))?;

    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOP),
            0,
            0,
            0,
            0,
            SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_NOSIZE,
        );
    }
    Ok(hwnd)
}

fn dpi_scale(hwnd: HWND) -> f32 {
    // SAFETY: `hwnd` is a valid Win32 window handle on the UI thread.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

fn apply_geometry_and_visibility(inner: &HostInner) {
    let MountState::Ready(live) = &inner.state else {
        return;
    };
    let hwnd = inner.hwnd;
    if hwnd.0.is_null() {
        return;
    }
    let scale = dpi_scale(hwnd);
    let (lx, ly, lw, lh) = inner.bounds;
    let pw = (lw.max(1.) * scale).round().max(1.) as i32;
    let ph = (lh.max(1.) * scale).round().max(1.) as i32;

    if inner.hidden_render {
        // Position the child window off-screen while keeping WebView2 visible
        // to Chromium's compositor so `CapturePreview` renders full frames.
        unsafe {
            let _ = MoveWindow(hwnd, OFFSCREEN_ORIGIN, OFFSCREEN_ORIGIN, pw, ph, false);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = live.controller.SetBounds(RECT {
                left: 0,
                top: 0,
                right: pw,
                bottom: ph,
            });
            let _ = live.controller.SetIsVisible(true);
        }
        return;
    }

    let px = (lx * scale).round() as i32;
    let py = (ly * scale).round() as i32;
    unsafe {
        let _ = MoveWindow(hwnd, px, py, pw, ph, false);
        let _ = live.controller.SetBounds(RECT {
            left: 0,
            top: 0,
            right: pw,
            bottom: ph,
        });
        let _ = live.controller.SetIsVisible(inner.visible);
        let _ = ShowWindow(
            hwnd,
            if inner.visible {
                SW_SHOWNOACTIVATE
            } else {
                SW_HIDE
            },
        );
    }
}

fn configure_webview(
    webview: &ICoreWebView2,
    controller: &ICoreWebView2Controller,
    env: &ICoreWebView2Environment,
    resources: PreparedContent,
    content: Content,
    background: COREWEBVIEW2_COLOR,
) -> windows::core::Result<()> {
    unsafe {
        if let Ok(controller2) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = controller2.SetDefaultBackgroundColor(background);
        }
        if let Ok(controller4) = controller.cast::<ICoreWebView2Controller4>() {
            let _ = controller4.SetAllowExternalDrop(false);
        }

        let settings = webview.Settings()?;
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetAreDevToolsEnabled(false);
        let _ = settings.SetIsScriptEnabled(true);
        let _ = settings.SetIsZoomControlEnabled(false);
        let _ = settings.SetAreDefaultContextMenusEnabled(true);
        if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
        }
        if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = s4.SetIsGeneralAutofillEnabled(false);
        }
        if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
            let _ = s5.SetIsPinchZoomEnabled(false);
        }
        if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
            let _ = s6.SetIsSwipeNavigationEnabled(false);
        }
        if let Ok(s9) = settings.cast::<ICoreWebView2Settings9>() {
            let _ = s9.SetIsNonClientRegionSupportEnabled(true);
        }

        let live_browser = content.entry.is_live_url();
        let restricted = live_browser && content.locked;
        if restricted {
            use webview2_com::{
                DownloadStartingEventHandler,
                Microsoft::Web::WebView2::Win32::{
                    COREWEBVIEW2_PERMISSION_STATE_DENY, ICoreWebView2_4,
                },
                PermissionRequestedEventHandler,
            };
            settings.SetIsWebMessageEnabled(false)?;
            settings.SetAreDefaultContextMenusEnabled(false)?;
            let mut token = 0;
            webview.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            webview.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        if !live_browser {
            // Inject IPC bridge + custom scheme fetch shim before any page script executes.
            let init_script = HSTRING::from(WEBVIEW2_INIT_SCRIPT);
            webview.AddScriptToExecuteOnDocumentCreated(&init_script, None)?;

            // Register custom protocol request filters.
            let filters = [
                format!("http://{SCHEME}.local/*"),
                format!("http://{LOCAL_SCHEME}.local/*"),
            ];
            for filter_str in filters {
                let filter = HSTRING::from(filter_str);
                if let Ok(wv22) = webview.cast::<ICoreWebView2_22>() {
                    wv22.AddWebResourceRequestedFilterWithRequestSourceKinds(
                        &filter,
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                        COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                    )?;
                } else {
                    webview.AddWebResourceRequestedFilter(
                        &filter,
                        COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                    )?;
                }
            }

            // Async custom protocol handler: keeps COM pointers strictly on the STA thread.
            let dispatcher_raw = environment::dispatcher_hwnd();
            let env_for_req = env.clone();
            let served = resources;
            let mut token: i64 = 0;
            webview.add_WebResourceRequested(
                &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let webview_req = args.Request()?;
                    let raw_uri = {
                        let mut uri = PWSTR::null();
                        webview_req.Uri(&mut uri)?;
                        take_pwstr(uri)
                    };
                    let Some((local, canonical_uri)) = revert_synthetic_uri(&raw_uri) else {
                        return Ok(());
                    };
                    let http_req = match build_http_request(&webview_req, &canonical_uri) {
                        Ok(req) => req,
                        Err(_) => return Ok(()),
                    };
                    let deferral = args.GetDeferral().ok();
                    let req_id =
                        environment::register_protocol_request(env_for_req.clone(), args, deferral);
                    let served_worker = served.clone();
                    std::thread::spawn(move || {
                        let resp = webview2_protocol_response(&served_worker, local, &http_req);
                        environment::complete_protocol_request_from_worker(
                            dispatcher_raw,
                            req_id,
                            resp,
                        );
                    });
                    Ok(())
                })),
                &mut token,
            )?;

            // IPC handler.
            if let Some(ipc) = content.ipc.clone() {
                let mut ipc_token: i64 = 0;
                webview.add_WebMessageReceived(
                    &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else {
                            return Ok(());
                        };
                        let source = {
                            let mut src = PWSTR::null();
                            args.Source(&mut src)?;
                            take_pwstr(src)
                        };
                        let body = {
                            let mut msg = PWSTR::null();
                            args.TryGetWebMessageAsString(&mut msg)?;
                            take_pwstr(msg)
                        };
                        ipc.accept(&source, body);
                        Ok(())
                    })),
                    &mut ipc_token,
                )?;
            }
        }

        // Navigation allowlist.
        let locked = content.locked;
        let frames = content.frames.clone();
        let mut nav_token: i64 = 0;
        let navigation = NavigationStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else {
                return Ok(());
            };
            let uri = {
                let mut u = PWSTR::null();
                args.Uri(&mut u)?;
                take_pwstr(u)
            };
            let allowed = allow_navigation(&uri, locked, live_browser, &frames)
                || revert_synthetic_uri(&uri).is_some_and(|(_, reverted)| {
                    allow_navigation(&reverted, locked, live_browser, &frames)
                });
            if !allowed {
                args.SetCancel(true)?;
            }
            Ok(())
        }));
        webview.add_NavigationStarting(&navigation, &mut nav_token)?;
        if restricted {
            webview.add_FrameNavigationStarting(&navigation, &mut nav_token)?;
        }

        // New-window requests open external HTTP(S) links in the default browser.
        let mut new_win_token: i64 = 0;
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let uri = {
                    let mut u = PWSTR::null();
                    args.Uri(&mut u)?;
                    take_pwstr(u)
                };
                if !restricted && (uri.starts_with("https://") || uri.starts_with("http://")) {
                    let _ = crate::platform::desktop::open_url(&uri);
                }
                args.SetHandled(true)?;
                Ok(())
            })),
            &mut new_win_token,
        )?;

        let entry = HSTRING::from(webview2_initial_url(&content.entry));
        webview.Navigate(&entry)?;
    }
    Ok(())
}

unsafe fn build_http_request(
    webview_request: &ICoreWebView2WebResourceRequest,
    canonical_uri: &str,
) -> Result<wry::http::Request<Vec<u8>>, String> {
    let mut builder = wry::http::Request::builder();
    let method = unsafe {
        let mut m = PWSTR::null();
        webview_request.Method(&mut m).map_err(|e| e.to_string())?;
        take_pwstr(m)
    };
    builder = builder.method(method.as_str());

    if let Ok(headers) = unsafe { webview_request.Headers() }
        && let Ok(iter) = unsafe { headers.GetIterator() }
    {
        let mut has_current = BOOL::default();
        if unsafe { iter.HasCurrentHeader(&mut has_current) }.is_ok() {
            while has_current.as_bool() {
                let mut key = PWSTR::null();
                let mut val = PWSTR::null();
                if unsafe { iter.GetCurrentHeader(&mut key, &mut val) }.is_ok() {
                    let k = take_pwstr(key);
                    let v = take_pwstr(val);
                    builder = builder.header(&k, &v);
                }
                if unsafe { iter.MoveNext(&mut has_current) }.is_err() {
                    break;
                }
            }
        }
    }

    let mut body = Vec::new();
    if let Ok(content) = unsafe { webview_request.Content() }
        && let Ok(stream) = content.cast::<IStream>()
    {
        let mut buf = [0u8; 4096];
        loop {
            let mut read = 0u32;
            let hr =
                unsafe { stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read)) };
            if hr.is_err() || read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
        }
    }

    builder
        .uri(canonical_uri)
        .body(body)
        .map_err(|e| e.to_string())
}

fn dispatch_capture(
    webview: &ICoreWebView2,
    crop: Option<(f32, f32, f32, f32)>,
    viewport: Option<(f32, f32)>,
    resized: bool,
    done: capture::CaptureCallback,
) {
    dispatch_capture_attempt(webview.clone(), crop, viewport, resized, 16, done);
}

fn dispatch_capture_attempt(
    webview: ICoreWebView2,
    crop: Option<(f32, f32, f32, f32)>,
    viewport: Option<(f32, f32)>,
    resized: bool,
    attempts_left: u8,
    done: capture::CaptureCallback,
) {
    // Wait until Chromium's renderer reports that its viewport has caught up
    // with any recent `SetBounds` resize before calling `CapturePreview`.
    let wv = webview.clone();
    let done_rc: Rc<RefCell<Option<capture::CaptureCallback>>> = Rc::new(RefCell::new(Some(done)));
    let done_cb = done_rc.clone();
    let check_script = HSTRING::from(
        "(() => { void document.body?.offsetHeight; return [window.innerWidth, window.innerHeight]; })()",
    );
    let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_, raw| {
        let Some(cb) = done_cb.borrow_mut().take() else {
            return Ok(());
        };
        let viewport_synced = match viewport {
            Some((vp_w, vp_h)) => serde_json::from_str::<[f32; 2]>(&raw)
                .map(|[iw, ih]| iw >= vp_w - 2. && ih >= vp_h - 2.)
                .unwrap_or(true),
            None => true,
        };
        if !viewport_synced && attempts_left > 0 {
            let wv_retry = wv.clone();
            environment::schedule_sta_timer(
                16,
                Box::new(move || {
                    dispatch_capture_attempt(wv_retry, crop, viewport, true, attempts_left - 1, cb);
                }),
            );
            return Ok(());
        }
        if resized {
            // Allow ~2 compositor frames after a bounds change so WebView2's
            // GPU backing surface matches the resized viewport before capture.
            let wv_final = wv.clone();
            environment::schedule_sta_timer(
                32,
                Box::new(move || {
                    capture::capture_preview_png(&wv_final, crop, viewport, cb);
                }),
            );
            return Ok(());
        }
        capture::capture_preview_png(&wv, crop, viewport, cb);
        Ok(())
    }));
    // SAFETY: `webview` is a live COM pointer on the STA UI thread.
    let started = unsafe { webview.ExecuteScript(&check_script, &handler) };
    if started.is_err()
        && let Some(cb) = done_rc.borrow_mut().take()
    {
        capture::capture_preview_png(&webview, crop, viewport, cb);
    }
}

impl BackendHost {
    pub(super) fn build(
        window: &impl HasWindowHandle,
        _window_key: u64,
        content: Content,
        dark: bool,
    ) -> Result<Self, String> {
        if wry::webview_version().is_err() {
            return Err(
                "Microsoft Edge WebView2 Runtime is not installed. Install WebView2 from https://developer.microsoft.com/en-us/microsoft-edge/webview2/ and reopen this document."
                    .to_owned(),
            );
        }

        let parent = match window
            .window_handle()
            .map_err(|e| format!("Invalid window handle: {e}"))?
            .as_raw()
        {
            RawWindowHandle::Win32(handle) => HWND(handle.hwnd.get() as *mut std::ffi::c_void),
            _ => return Err("Unsupported non-Win32 window handle for WebView2.".to_owned()),
        };

        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let hwnd = create_container_hwnd(parent)?;
        let resources = content.clone().prepare();
        let background = if dark {
            COREWEBVIEW2_COLOR {
                A: 255,
                R: 24,
                G: 24,
                B: 27,
            }
        } else {
            COREWEBVIEW2_COLOR {
                A: 255,
                R: 255,
                G: 255,
                B: 255,
            }
        };

        let inner = Rc::new(RefCell::new(HostInner {
            hwnd,
            resources: resources.clone(),
            bounds: (0., 0., 1., 1.),
            visible: false,
            hidden_render: false,
            bounds_dirty: true,
            dropped: false,
            state: MountState::Mounting {
                scripts: Vec::new(),
                snapshots: Vec::new(),
                reload: false,
            },
        }));

        let weak_env: Weak<RefCell<HostInner>> = Rc::downgrade(&inner);
        environment::acquire(move |env_result| {
            let Some(host_rc) = weak_env.upgrade() else {
                return;
            };
            let (hwnd, dropped) = {
                let g = host_rc.borrow();
                (g.hwnd, g.dropped)
            };
            if dropped || hwnd.0.is_null() {
                return;
            }
            let env = match env_result {
                Ok(env) => env,
                Err(_) => {
                    fail_mounting(&host_rc);
                    return;
                }
            };

            let weak_ctrl = Rc::downgrade(&host_rc);
            let env_for_cb = env.clone();
            let resources_cb = resources.clone();
            let content_cb = content.clone();

            let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |error_code, controller| {
                    let Some(host_rc) = weak_ctrl.upgrade() else {
                        if let Some(ctrl) = controller {
                            unsafe {
                                let _ = ctrl.Close();
                            }
                        }
                        return Ok(());
                    };
                    if host_rc.borrow().dropped {
                        if let Some(ctrl) = controller {
                            unsafe {
                                let _ = ctrl.Close();
                            }
                        }
                        return Ok(());
                    }
                    let controller = match error_code {
                        Ok(()) => match controller {
                            Some(ctrl) => ctrl,
                            None => {
                                fail_mounting(&host_rc);
                                return Err(windows::core::Error::from(E_POINTER));
                            }
                        },
                        Err(_) => {
                            fail_mounting(&host_rc);
                            return Ok(());
                        }
                    };
                    let webview = match unsafe { controller.CoreWebView2() } {
                        Ok(wv) => wv,
                        Err(_) => {
                            unsafe {
                                let _ = controller.Close();
                            }
                            fail_mounting(&host_rc);
                            return Ok(());
                        }
                    };
                    if configure_webview(
                        &webview,
                        &controller,
                        &env_for_cb,
                        resources_cb.clone(),
                        content_cb.clone(),
                        background,
                    )
                    .is_err()
                    {
                        unsafe {
                            let _ = controller.Close();
                        }
                        fail_mounting(&host_rc);
                        return Ok(());
                    }

                    let (scripts, snapshots, reload) = {
                        let mut g = host_rc.borrow_mut();
                        let prev = std::mem::replace(
                            &mut g.state,
                            MountState::Ready(LiveView {
                                controller,
                                webview: webview.clone(),
                                _env: env_for_cb.clone(),
                            }),
                        );
                        apply_geometry_and_visibility(&g);
                        match prev {
                            MountState::Mounting {
                                scripts,
                                snapshots,
                                reload,
                            } => (scripts, snapshots, reload),
                            _ => (Vec::new(), Vec::new(), false),
                        }
                    };

                    if reload {
                        let entry = HSTRING::from(webview2_initial_url(&content_cb.entry));
                        unsafe {
                            let _ = webview.Navigate(&entry);
                        }
                    }
                    for script in scripts {
                        let src = HSTRING::from(script);
                        unsafe {
                            let _ = webview.ExecuteScript(&src, None);
                        }
                    }
                    for snap in snapshots {
                        dispatch_capture(&webview, snap.crop, snap.viewport, true, snap.done);
                    }
                    Ok(())
                },
            ));

            // Non-blocking COM controller creation: zero nested Win32 message pump.
            let private_required = content.locked && content.entry.is_live_url();
            let started = unsafe {
                if let Ok(env10) = env.cast::<ICoreWebView2Environment10>() {
                    if let Ok(opts) = env10.CreateCoreWebView2ControllerOptions() {
                        if opts.SetIsInPrivateModeEnabled(true).is_err() && private_required {
                            return fail_mounting(&host_rc);
                        }
                        if let Ok(opts3) = opts.cast::<ICoreWebView2ControllerOptions3>() {
                            let _ = opts3.SetDefaultBackgroundColor(background);
                        }
                        env10.CreateCoreWebView2ControllerWithOptions(hwnd, &opts, &ctrl_handler)
                    } else if private_required {
                        return fail_mounting(&host_rc);
                    } else {
                        env.CreateCoreWebView2Controller(hwnd, &ctrl_handler)
                    }
                } else if private_required {
                    return fail_mounting(&host_rc);
                } else {
                    env.CreateCoreWebView2Controller(hwnd, &ctrl_handler)
                }
            };
            if started.is_err() {
                fail_mounting(&host_rc);
            }
        });

        Ok(Self { inner })
    }

    #[allow(dead_code)]
    pub(super) fn phase(&self) -> LifecyclePhase {
        match &self.inner.borrow().state {
            MountState::Mounting { .. } => LifecyclePhase::Mounting,
            MountState::Ready(_) => LifecyclePhase::Ready,
            MountState::Failed => LifecyclePhase::Failed,
        }
    }

    pub(super) fn place(&self, bounds: (f32, f32, f32, f32)) {
        let mut g = self.inner.borrow_mut();
        let next = (bounds.0, bounds.1, bounds.2.max(1.), bounds.3.max(1.));
        if g.hidden_render || g.bounds != next {
            g.hidden_render = false;
            g.bounds = next;
            g.bounds_dirty = true;
            apply_geometry_and_visibility(&g);
        }
    }

    pub(super) fn place_clipped(
        &self,
        _bounds: (f32, f32, f32, f32),
        visible: (f32, f32, f32, f32),
        _radius: f32,
    ) {
        self.place(visible);
    }

    pub(super) fn showing_rect(&self, fallback: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
        let current = self.inner.borrow().bounds;
        if current.2 > 0. && current.3 > 0. {
            current
        } else {
            fallback
        }
    }

    pub(super) fn set_visible(&self, show: bool) {
        let mut g = self.inner.borrow_mut();
        // Hidden render-service hosts live off-screen and stay compositor-visible.
        if g.hidden_render && !show {
            return;
        }
        if g.visible != show {
            g.visible = show;
            apply_geometry_and_visibility(&g);
        }
    }

    pub(super) fn apply_occlusion(&self, occlusion: &LocalOcclusion) -> bool {
        // Win32 child HWNDs cannot cut rounded floating-menu holes cleanly;
        // hide the child HWND only when an opaque floating overlay (`visual_holes`)
        // intersects it. Transparent resize lanes (`passthrough_rects`) and
        // `drag_shield` must never hide the WebView.
        occlusion.visual_holes.is_empty()
    }

    pub(super) fn yield_focus_to_window(&self) {}

    pub(super) fn reload(&self) {
        let mut g = self.inner.borrow_mut();
        let target = webview2_initial_url(&g.resources.entry);
        match &mut g.state {
            MountState::Ready(live) => {
                let entry = HSTRING::from(target);
                unsafe {
                    let _ = live.webview.Navigate(&entry);
                }
            }
            MountState::Mounting { reload, .. } => {
                *reload = true;
            }
            MountState::Failed => {}
        }
    }

    pub(super) fn evaluate(&self, script: &str) {
        let mut g = self.inner.borrow_mut();
        match &mut g.state {
            MountState::Ready(live) => {
                let src = HSTRING::from(script);
                unsafe {
                    let _ = live.webview.ExecuteScript(&src, None);
                }
            }
            MountState::Mounting { scripts, .. } => {
                scripts.push(script.to_owned());
            }
            MountState::Failed => {}
        }
    }

    pub(super) fn resize_hidden(&self, width: f32, height: f32) {
        let mut g = self.inner.borrow_mut();
        let prev_w = if g.hidden_render { g.bounds.2 } else { 0. };
        let prev_h = if g.hidden_render { g.bounds.3 } else { 0. };
        let canvas_w = width.max(HIDDEN_RENDER_MIN_W).max(prev_w);
        let canvas_h = height.max(HIDDEN_RENDER_MIN_H).max(prev_h);
        let next = (0., 0., canvas_w, canvas_h);
        if !g.hidden_render || g.bounds != next {
            g.hidden_render = true;
            g.bounds = next;
            g.bounds_dirty = true;
            apply_geometry_and_visibility(&g);
        }
    }

    pub(super) fn has_native_capture(&self) -> bool {
        true
    }

    pub(super) fn snapshot(
        &self,
        rect: (f32, f32, f32, f32),
        _width: f32,
        done: Box<dyn FnOnce(Option<Vec<u8>>)>,
    ) {
        let mut g = self.inner.borrow_mut();
        let viewport = (g.bounds.2.max(1.), g.bounds.3.max(1.));
        let resized = std::mem::take(&mut g.bounds_dirty);
        match &mut g.state {
            MountState::Ready(live) => {
                let wv = live.webview.clone();
                drop(g);
                dispatch_capture(&wv, Some(rect), Some(viewport), resized, done);
            }
            MountState::Mounting { snapshots, .. } => {
                snapshots.push(PendingSnapshot {
                    crop: Some(rect),
                    viewport: Some(viewport),
                    done,
                });
            }
            MountState::Failed => {
                drop(g);
                done(None);
            }
        }
    }

    pub(super) fn capture_png(
        &self,
        crop: Option<(f32, f32, f32, f32)>,
        viewport: Option<(f32, f32)>,
        done: Box<dyn FnOnce(Option<Vec<u8>>)>,
    ) {
        let mut g = self.inner.borrow_mut();
        let fallback_vp = (g.bounds.2.max(1.), g.bounds.3.max(1.));
        let vp = viewport.or(Some(fallback_vp));
        let resized = std::mem::take(&mut g.bounds_dirty);
        match &mut g.state {
            MountState::Ready(live) => {
                let wv = live.webview.clone();
                drop(g);
                dispatch_capture(&wv, crop, vp, resized, done);
            }
            MountState::Mounting { snapshots, .. } => {
                snapshots.push(PendingSnapshot {
                    crop,
                    viewport: vp,
                    done,
                });
            }
            MountState::Failed => {
                drop(g);
                done(None);
            }
        }
    }

    #[cfg(feature = "dev-capture")]
    pub(super) fn is_ready(&self) -> bool {
        matches!(self.inner.borrow().state, MountState::Ready(_))
    }

    #[cfg(feature = "dev-capture")]
    pub(super) fn eval_with_callback(
        &self,
        script: &str,
        cb: impl FnOnce(String) + 'static,
    ) -> Result<(), String> {
        let wv = match &self.inner.borrow().state {
            MountState::Ready(live) => live.webview.clone(),
            MountState::Mounting { .. } => return Err("WebView2 is still mounting".to_owned()),
            MountState::Failed => return Err("WebView2 failed to mount".to_owned()),
        };
        let src = HSTRING::from(script);
        let mut cb_slot = Some(cb);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |_, raw| {
            if let Some(callback) = cb_slot.take() {
                callback(raw);
            }
            Ok(())
        }));
        unsafe { wv.ExecuteScript(&src, &handler) }.map_err(|e| e.to_string())
    }
}

fn fail_mounting(host_rc: &Rc<RefCell<HostInner>>) {
    let snapshots = {
        let mut g = host_rc.borrow_mut();
        match std::mem::replace(&mut g.state, MountState::Failed) {
            MountState::Mounting { snapshots, .. } => snapshots,
            _ => Vec::new(),
        }
    };
    for snap in snapshots {
        (snap.done)(None);
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/unit/po_file_bench/web_host/backend/windows/mod.rs"]
mod unit_tests;
