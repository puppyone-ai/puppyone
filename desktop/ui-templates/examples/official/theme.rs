//! Omit a field to inherit its native default. The exporter calls this once
//! for each appearance. Uncomment a line to override just that colour.
use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    // t.style.agent_sidebar = Some(rgb(if is_dark() { 0x162420 } else { 0xdce5e0 }));
    // t.style.user_bubble = Some(rgb(if is_dark() { 0x234037 } else { 0xd6e9e1 }));
    // t.markdown.heading_color = Some(rgb(0x369478));
    let _ = t;
}
