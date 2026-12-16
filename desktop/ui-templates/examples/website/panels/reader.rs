//! Copy this file into your style's panels/ directory. Replace the URL with
//! your HTTPS site. Approval and stop controls are supplied by the desktop.
use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    panel()
        .size_full()
        .child(webview("https://example.com/").flex_1())
}
