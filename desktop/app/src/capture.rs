//! Opt-in OS-composited screenshot, including native child views (or, with
//! `PUPPYONE_SCREENSHOT_OFFSCREEN`, GPUI's own frame rendered off screen).
//! Never used as a rendering substitute for the live editor.
use gpui::{App, Window};
use std::path::PathBuf;
/// Dev-capture: an accessory process (no Dock icon, never frontmost).
#[cfg(all(target_os = "macos", feature = "dev-capture"))]
pub fn run_in_background() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}
/// Dev-capture: order the window behind all others without activating it.
#[cfg(all(target_os = "macos", feature = "dev-capture"))]
pub fn send_to_back(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: GPUI owns this live NSView; only accessed on AppKit's main thread.
    let view = unsafe { &*handle.ns_view.as_ptr().cast::<objc2_app_kit::NSView>() };
    if let Some(window) = view.window() {
        window.orderBack(None);
    }
}
/// Dev-capture: GPUI stops a window's display link while it is occluded, and
/// the lab window waits behind every other one. Drive frames through the
/// view's `displayLayer:` (GPUI's native frame callback) until it closes.
#[cfg(all(target_os = "macos", feature = "dev-capture"))]
pub fn pump_frames(window: &mut Window, cx: &mut App) {
    use objc2::runtime::AnyObject;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    fn ns_view(window: &Window) -> Option<*mut AnyObject> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::AppKit(handle) => Some(handle.ns_view.as_ptr().cast()),
            _ => None,
        }
    }
    window
        .spawn(cx, async move |cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let Ok(Some(view)) = cx.update(|window, _| ns_view(window)) else {
                    break;
                };
                // SAFETY: the window was alive a moment ago on this same main
                // thread and nothing runs in between; the frame callback is
                // invoked outside any GPUI update, as AppKit would.
                unsafe {
                    let _: () =
                        objc2::msg_send![&*view, displayLayer: std::ptr::null_mut::<AnyObject>()];
                }
            }
        })
        .detach();
}
#[cfg(all(not(target_os = "macos"), feature = "dev-capture"))]
pub fn run_in_background() {}
#[cfg(all(not(target_os = "macos"), feature = "dev-capture"))]
pub fn pump_frames(_: &mut Window, _: &mut App) {}
#[cfg(all(not(target_os = "macos"), feature = "dev-capture"))]
pub fn send_to_back(_: &Window) {}
/// Dev-capture with `PUPPYONE_SCREENSHOT_OFFSCREEN`: the window's last frame
/// rendered off screen. GPUI's content only (no native child views or
/// traffic lights), but it does not depend on a window behind every other
/// one presenting its frames, which macOS stops doing while it is covered.
#[cfg(all(target_os = "macos", feature = "dev-capture"))]
fn schedule_offscreen(
    window: &Window,
    cx: &App,
    path: PathBuf,
    geometry: serde_json::Value,
) -> anyhow::Result<()> {
    window
        .spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            // Native web content is not in GPUI's frame: composite WebKit's
            // own snapshots of it where each host sits.
            #[cfg(target_os = "macos")]
            let snapshots = cx
                .update(|window, _| crate::web_host::snapshots(window))
                .unwrap_or_default();
            #[cfg(target_os = "macos")]
            for _ in 0..200 {
                if snapshots.iter().all(|s| s.png.borrow().is_some()) {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
            }
            let _ = cx.update(|window, _| {
                let scale = window.scale_factor();
                let result = window.render_to_image().and_then(|mut image| {
                    #[cfg(target_os = "macos")]
                    for snapshot in &snapshots {
                        let Some(Some(png)) = snapshot.png.borrow().clone() else {
                            continue;
                        };
                        let (x, y, w, h) = snapshot.bounds;
                        let content = image::load_from_memory(&png)?.resize_exact(
                            (w * scale).round() as u32,
                            (h * scale).round() as u32,
                            image::imageops::FilterType::Triangle,
                        );
                        image::imageops::overlay(
                            &mut image,
                            &content.to_rgba8(),
                            (x * scale).round() as i64,
                            (y * scale).round() as i64,
                        );
                    }
                    #[cfg(not(target_os = "macos"))]
                    let _ = scale;
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    image.save(&path)?;
                    std::fs::write(
                        path.with_extension("json"),
                        serde_json::to_vec_pretty(&geometry)?,
                    )?;
                    Ok(())
                });
                if let Err(error) = result {
                    po_platform::diagnosticln!("Screenshot failed: {error:#}");
                }
                window.remove_window();
            });
        })
        .detach();
    Ok(())
}
#[cfg(target_os = "macos")]
pub fn schedule(
    window: &Window,
    cx: &App,
    path: PathBuf,
    geometry: &impl serde::Serialize,
) -> anyhow::Result<()> {
    let geometry = serde_json::to_value(geometry)?;
    #[cfg(feature = "dev-capture")]
    if std::env::var_os("PUPPYONE_SCREENSHOT_OFFSCREEN").is_some() {
        return schedule_offscreen(window, cx, path, geometry);
    }
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window)?.as_raw() else {
        anyhow::bail!("Expected AppKit window");
    };
    // SAFETY: GPUI owns this live NSView; only accessed on AppKit's main thread.
    let view = unsafe { &*handle.ns_view.as_ptr().cast::<objc2_app_kit::NSView>() };
    let id = view
        .window()
        .ok_or_else(|| anyhow::anyhow!("Missing native window"))?
        .windowNumber();
    window
        .spawn(cx, async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    let status = crate::platform::process::command("/usr/sbin/screencapture")
                        .args(["-x", "-o", "-l", &id.to_string()])
                        .arg(&path)
                        .status()?;
                    anyhow::ensure!(status.success(), "OS screenshot failed: {status}");
                    std::fs::write(
                        path.with_extension("json"),
                        serde_json::to_vec_pretty(&geometry)?,
                    )?;
                    Ok::<(), anyhow::Error>(())
                })
                .await;
            let _ = cx.update(|window, _| {
                if let Err(error) = result {
                    po_platform::diagnosticln!("Screenshot failed: {error:#}");
                }
                window.remove_window();
            });
        })
        .detach();
    Ok(())
}
#[cfg(not(target_os = "macos"))]
pub fn schedule(_: &Window, _: &App, _: PathBuf, _: &impl serde::Serialize) -> anyhow::Result<()> {
    anyhow::bail!("OS screenshot capture is currently implemented for macOS")
}
