use gpui_kit::Styled;
use po_ui_templates::surface::*;

pub fn view() -> Widget {
    panel()
        .size_full()
        .child(webview("https://www.douyin.com/").flex_1())
}
