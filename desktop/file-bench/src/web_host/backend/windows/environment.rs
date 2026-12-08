//! Application-wide singleton `ICoreWebView2Environment` manager and STA UI
//! thread dispatcher for Windows WebView2.
//!
//! Why this exists:
//! 1. Calling `wry::WebViewBuilder::build_as_child()` inside GPUI's `render()`
//!    or `update()` spins `webview2_com::wait_with_pump`, pumping Win32
//!    messages while GPUI still holds a mutable borrow of `AppCell` -> instant
//!    `RefCell already borrowed` panic.
//! 2. Creating an `ICoreWebView2Environment` asynchronously with
//!    `CreateCoreWebView2EnvironmentWithOptions` never spins a nested message
//!    loop: Windows delivers the completion callback cleanly on the main
//!    message loop outside any GPUI `AppCell` borrow.
//! 3. Sharing a single `ICoreWebView2Environment` under
//!    `%LOCALAPPDATA%\PuppyOne GPUI\Cache\WebView2` eliminates per-document
//!    browser process cold starts and leaked temporary folders.
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    fmt::Write as _,
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2EnvironmentCompletedHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT, CreateCoreWebView2EnvironmentWithOptions,
        ICoreWebView2Deferral, ICoreWebView2Environment, ICoreWebView2EnvironmentOptions,
        ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2WebResourceResponse,
    },
};
use windows::{
    Win32::{
        Foundation::{E_POINTER, HWND, LPARAM, LRESULT, WPARAM},
        Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            Shell::SHCreateMemStream,
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, HWND_MESSAGE, KillTimer, PostMessageW,
                RegisterClassExW, RegisterWindowMessageW, SetTimer, WINDOW_EX_STYLE, WINDOW_STYLE,
                WM_TIMER, WNDCLASSEXW,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

type EnvCallback = Box<dyn FnOnce(Result<ICoreWebView2Environment, String>)>;

enum EnvState {
    Idle,
    Creating(Vec<EnvCallback>),
    Ready(ICoreWebView2Environment),
    Failed,
}

struct PendingProtocolResponse {
    env: ICoreWebView2Environment,
    args: ICoreWebView2WebResourceRequestedEventArgs,
    deferral: Option<ICoreWebView2Deferral>,
}

struct CompletedProtocolPayload {
    request_id: u64,
    response: wry::http::Response<std::borrow::Cow<'static, [u8]>>,
}

static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_TIMER_ID: AtomicU64 = AtomicU64::new(1);
static DISPATCH_MSG: OnceLock<u32> = OnceLock::new();
static COMPLETED_RESPONSES: OnceLock<Mutex<VecDeque<CompletedProtocolPayload>>> = OnceLock::new();

thread_local! {
    static ENV_STATE: RefCell<EnvState> = const { RefCell::new(EnvState::Idle) };
    static DISPATCHER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static PENDING_REQUESTS: RefCell<HashMap<u64, PendingProtocolResponse>> = RefCell::new(HashMap::new());
    static PENDING_TIMERS: RefCell<HashMap<usize, Box<dyn FnOnce()>>> = RefCell::new(HashMap::new());
}

fn completed_queue() -> &'static Mutex<VecDeque<CompletedProtocolPayload>> {
    COMPLETED_RESPONSES.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn dispatch_message_id() -> u32 {
    *DISPATCH_MSG
        .get_or_init(|| unsafe { RegisterWindowMessageW(w!("PuppyOne::WebView2Dispatch")) })
}

/// Ensures the process-wide hidden message-only STA dispatcher window exists.
/// Worker threads post `dispatch_message_id()` to this `HWND` so COM calls
/// (`CreateWebResourceResponse`, `SetResponse`, `Deferral::Complete`) always
/// execute on the WebView2 STA thread.
pub(super) fn dispatcher_hwnd() -> isize {
    DISPATCHER_HWND.with(|slot| {
        if let Some(hwnd) = *slot.borrow() {
            return hwnd.0 as isize;
        }
        unsafe extern "system" fn wnd_proc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            if msg == dispatch_message_id() {
                drain_completed_protocol_responses();
                return LRESULT(0);
            }
            if msg == WM_TIMER {
                let id = wparam.0;
                unsafe {
                    let _ = KillTimer(Some(hwnd), id);
                }
                let cb = PENDING_TIMERS.with(|map| map.borrow_mut().remove(&id));
                if let Some(cb) = cb {
                    cb();
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        let class_name = w!("PuppyOneWebView2StaDispatcher");
        let hinstance = unsafe { GetModuleHandleW(PCWSTR::null()).unwrap_or_default() };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        unsafe {
            let _ = RegisterClassExW(&wc);
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(hinstance.into()),
                None,
            )
            .unwrap_or_default()
        };
        *slot.borrow_mut() = Some(hwnd);
        hwnd.0 as isize
    })
}

/// Schedules a one-shot callback on the WebView2 STA UI thread after `delay_ms`
/// without spawning threads or spinning a nested Win32 message loop.
pub(super) fn schedule_sta_timer(delay_ms: u32, callback: Box<dyn FnOnce()>) {
    let raw = dispatcher_hwnd();
    if raw == 0 {
        callback();
        return;
    }
    let id = (NEXT_TIMER_ID.fetch_add(1, Ordering::Relaxed) as usize).max(1);
    PENDING_TIMERS.with(|map| {
        map.borrow_mut().insert(id, callback);
    });
    let hwnd = HWND(raw as *mut std::ffi::c_void);
    // SAFETY: `hwnd` is the process-lifetime STA dispatcher `HWND_MESSAGE`.
    let armed = unsafe { SetTimer(Some(hwnd), id, delay_ms.max(1), None) };
    if armed == 0
        && let Some(cb) = PENDING_TIMERS.with(|map| map.borrow_mut().remove(&id))
    {
        cb();
    }
}

/// Registers an in-flight COM protocol request on the STA thread so its COM
/// interfaces never cross thread boundaries. Returns a numeric token for the
/// background worker to reply with [`complete_protocol_request_from_worker`].
pub(super) fn register_protocol_request(
    env: ICoreWebView2Environment,
    args: ICoreWebView2WebResourceRequestedEventArgs,
    deferral: Option<ICoreWebView2Deferral>,
) -> u64 {
    let id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    PENDING_REQUESTS.with(|map| {
        map.borrow_mut().insert(
            id,
            PendingProtocolResponse {
                env,
                args,
                deferral,
            },
        );
    });
    id
}

/// Delivers a computed HTTP response from a background thread back to the STA
/// dispatcher `HWND`.
pub(super) fn complete_protocol_request_from_worker(
    dispatcher_raw: isize,
    request_id: u64,
    response: wry::http::Response<std::borrow::Cow<'static, [u8]>>,
) {
    if let Ok(mut queue) = completed_queue().lock() {
        queue.push_back(CompletedProtocolPayload {
            request_id,
            response,
        });
    }
    if dispatcher_raw != 0 {
        // SAFETY: `dispatcher_raw` is a process-lifetime `HWND_MESSAGE` created on the UI thread.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(dispatcher_raw as *mut std::ffi::c_void)),
                dispatch_message_id(),
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

fn drain_completed_protocol_responses() {
    loop {
        let next = completed_queue()
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front());
        let Some(payload) = next else {
            break;
        };
        let pending = PENDING_REQUESTS.with(|map| map.borrow_mut().remove(&payload.request_id));
        let Some(pending) = pending else {
            continue;
        };
        // SAFETY: executing on the COM STA UI thread that created `env`/`args`/`deferral`.
        unsafe {
            if let Ok(com_resp) = build_com_response(&pending.env, &payload.response) {
                let _ = pending.args.SetResponse(&com_resp);
            }
            if let Some(deferral) = pending.deferral {
                let _ = deferral.Complete();
            }
        }
    }
}

unsafe fn build_com_response(
    env: &ICoreWebView2Environment,
    sent: &wry::http::Response<std::borrow::Cow<'static, [u8]>>,
) -> windows::core::Result<ICoreWebView2WebResourceResponse> {
    let status = sent.status();
    let status_code = status.as_u16() as i32;
    let reason = HSTRING::from(status.canonical_reason().unwrap_or("OK"));

    let mut headers_text = String::new();
    for (name, value) in sent.headers().iter() {
        if let Ok(val) = value.to_str() {
            let _ = writeln!(headers_text, "{}: {val}", name.as_str());
        }
    }
    let headers_hstring = HSTRING::from(headers_text);

    let body = sent.body();
    let stream = if body.is_empty() {
        None
    } else {
        unsafe { SHCreateMemStream(Some(body)) }
    };
    unsafe {
        env.CreateWebResourceResponse(stream.as_ref(), status_code, &reason, &headers_hstring)
    }
}

fn shared_user_data_dir() -> PathBuf {
    let dir = crate::platform::paths::cache_dir().join("WebView2");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn fallback_session_user_data_dir() -> PathBuf {
    let base = crate::platform::paths::cache_dir().join("WebView2-sessions");
    // Best-effort cleanup of stale fallback directories from exited processes.
    if let Ok(entries) = std::fs::read_dir(&base) {
        let cutoff =
            std::time::SystemTime::now().checked_sub(std::time::Duration::from_secs(24 * 60 * 60));
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir()
                && let Some(cutoff) = cutoff
                && entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|mtime| mtime < cutoff)
            {
                let _ = std::fs::remove_dir_all(&path);
            }
        }
    }
    let dir = base.join(format!("pid-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn settle_environment(outcome: Result<ICoreWebView2Environment, String>) {
    let waiters = ENV_STATE.with(|state| {
        let mut guard = state.borrow_mut();
        match std::mem::replace(
            &mut *guard,
            match &outcome {
                Ok(env) => EnvState::Ready(env.clone()),
                Err(_) => EnvState::Failed,
            },
        ) {
            EnvState::Creating(waiters) => waiters,
            _ => Vec::new(),
        }
    });
    for waiter in waiters {
        waiter(outcome.clone());
    }
}

/// Acquires the process-wide singleton `ICoreWebView2Environment` without
/// blocking or pumping a nested Win32 message loop.
pub(super) fn acquire(callback: impl FnOnce(Result<ICoreWebView2Environment, String>) + 'static) {
    // Ensure STA COM and our message-only dispatcher exist before any callback fires.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let _ = dispatcher_hwnd();

    enum Action {
        Immediate(Result<ICoreWebView2Environment, String>, EnvCallback),
        Queued,
        StartCreate,
    }

    let action = ENV_STATE.with(|state| {
        let mut guard = state.borrow_mut();
        match &mut *guard {
            EnvState::Ready(env) => Action::Immediate(Ok(env.clone()), Box::new(callback)),
            EnvState::Creating(waiters) => {
                waiters.push(Box::new(callback));
                Action::Queued
            }
            EnvState::Idle | EnvState::Failed => {
                *guard = EnvState::Creating(vec![Box::new(callback)]);
                Action::StartCreate
            }
        }
    });

    match action {
        Action::Immediate(result, cb) => cb(result),
        Action::Queued => {}
        Action::StartCreate => start_create_environment(shared_user_data_dir(), true),
    }
}

fn start_create_environment(dir: PathBuf, allow_fallback: bool) {
    let data_dir = HSTRING::from(dir.as_os_str());
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_additional_browser_arguments(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection".to_owned(),
        );
        options.set_are_browser_extensions_enabled(false);
        options.set_scroll_bar_style(COREWEBVIEW2_SCROLLBAR_STYLE_DEFAULT);

        let lcid = GetUserDefaultUILanguage();
        let mut lang = [0u16; 85];
        let len = LCIDToLocaleName(lcid as u32, Some(&mut lang), LOCALE_ALLOW_NEUTRAL_NAMES);
        if len > 1 {
            let tag = String::from_utf16_lossy(&lang[..(len as usize - 1)]);
            if !tag.is_empty() {
                options.set_language(tag);
            }
        }
    }

    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            let outcome = match error_code {
                Ok(()) => {
                    environment.ok_or_else(|| windows::core::Error::from(E_POINTER).to_string())
                }
                Err(err) => Err(format!("WebView2 environment failed: {err}")),
            };
            if outcome.is_err() && allow_fallback {
                // Another process/channel may hold the shared user-data folder
                // with incompatible options (`ERROR_INVALID_STATE`). Retry once
                // in a per-process session folder so WebView2 never stalls.
                start_create_environment(fallback_session_user_data_dir(), false);
                return Ok(());
            }
            settle_environment(outcome);
            Ok(())
        },
    ));

    let env_options: ICoreWebView2EnvironmentOptions = options.into();
    // SAFETY: Non-blocking COM call on the STA UI thread; completion arrives
    // asynchronously on the normal Win32 message loop without nested pumping.
    let started = unsafe {
        CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &data_dir, &env_options, &handler)
    };
    if let Err(err) = started {
        if allow_fallback {
            start_create_environment(fallback_session_user_data_dir(), false);
        } else {
            settle_environment(Err(format!("WebView2 failed to initialize: {err}")));
        }
    }
}
