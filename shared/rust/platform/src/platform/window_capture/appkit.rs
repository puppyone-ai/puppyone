//! Window identity for OS screenshots, plus developer-only controls for
//! unobtrusive captures. All AppKit calls run on the main thread.
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::NSView;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(super) fn view(window: &impl HasWindowHandle) -> anyhow::Result<Retained<NSView>> {
    anyhow::ensure!(
        MainThreadMarker::new().is_some(),
        "Expected AppKit main thread"
    );
    let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
        anyhow::bail!("Expected AppKit window");
    };
    // SAFETY: the acquired handle borrows a live AppKit NSView. Retain it
    // before returning control to the window event loop.
    unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }
        .ok_or_else(|| anyhow::anyhow!("Missing AppKit view"))
}

#[cfg(feature = "dev-capture")]
pub fn run_in_background() {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

#[cfg(feature = "dev-capture")]
pub fn send_to_back(window: &impl HasWindowHandle) {
    if let Some(window) = view(window).ok().and_then(|view| view.window()) {
        window.orderBack(None);
    }
}

/// Capture the current view on the main thread, then dispatch the native
/// frame callback *after* returning from the window's update transaction.
#[cfg(feature = "dev-capture")]
pub fn display_callback<W: HasWindowHandle>(window: &W) -> Option<impl FnOnce() + use<W>> {
    use objc2::runtime::AnyObject;
    let view = view(window).ok()?;
    Some(move || {
        // SAFETY: the retained view is the window's main-thread display
        // delegate. An occluded capture calls it with no layer, like AppKit.
        unsafe {
            let _: () = objc2::msg_send![&*view, displayLayer: std::ptr::null_mut::<AnyObject>()];
        }
    })
}
