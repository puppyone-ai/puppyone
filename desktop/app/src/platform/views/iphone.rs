//! Desktop presentation adapter. Test windows use the explicit sample source
//! instead of launching applications or reading WindowServer content.
use crate::platform::iphone_mirroring as native;
pub(crate) use native::{Capture, Frame, State};

pub(crate) fn available() -> bool {
    !cfg!(test) && native::available()
}

pub(crate) fn activate() {
    if available() {
        native::activate();
    }
}

pub(crate) fn surface(frame: &Frame) -> gpui::AnyElement {
    #[cfg(target_os = "macos")]
    {
        use gpui::prelude::*;
        gpui::surface(frame.clone()).size_full().into_any_element()
    }
    #[cfg(not(target_os = "macos"))]
    match *frame {}
}
