//! The radio artwork stays dark in both modes. Use a lighter dusk surface
//! by day so native controls and selected rows still read against the image.
use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let dark = is_dark();
    let sky = rgb(if dark { 0x0a0820 } else { 0x241935 });
    let panel = rgb(if dark { 0x17112f } else { 0x37244b });
    let raised = rgb(if dark { 0x251942 } else { 0x493265 });
    let ink = rgb(if dark { 0xffefdc } else { 0xfff7ed });
    let signal = rgb(if dark { 0x62fef7 } else { 0x93fff9 });
    let s = &mut t.style;
    s.surface_canvas = Some(sky);
    s.surface_chrome = Some(sky);
    s.surface_panel = Some(panel);
    s.surface_panel_raised = Some(raised);
    s.surface_overlay = Some(raised);
    s.surface_inset = Some(sky);
    s.surface_editor = Some(panel);
    s.canvas = Some(sky);
    s.header = Some(sky);
    s.sidebar = Some(panel);
    s.agent_sidebar = Some(panel);
    s.user_bubble = Some(rgb(if dark { 0x4b1738 } else { 0x692941 }));
    s.text = Some(ink);
    s.text_muted = Some(rgb(0xe0d6ee));
    s.text_subtle = Some(rgb(0xcabbe4));
    s.text_disabled = Some(rgb(0x998cac));
    s.text_inverse = Some(sky);
    s.border = Some(rgba(0xe5c8ff45));
    s.border_strong = Some(rgba(0xf6dfff70));
    s.border_subtle = Some(rgba(0xe5c8ff27));
    s.divider = Some(rgba(0xe5c8ff39));
    s.control = Some(rgba(0xe5c8ff1c));
    s.control_hover = Some(rgba(0xe5c8ff36));
    s.hover = Some(rgba(0xffefff19));
    s.active = Some(rgba(0xffefff28));
    s.selected = Some(rgb(if dark { 0x42345d } else { 0x5b4279 }));
    s.focus_ring = Some(signal);
    s.accent = Some(signal);
    s.accent_text = Some(signal);
    t.markdown.content_color = Some(ink);
    t.markdown.surface_background = Some(panel);
    t.markdown.link_color = Some(signal);
    t.table.surface_color = Some(ink);
    t.table.surface_background = Some(panel);
}
