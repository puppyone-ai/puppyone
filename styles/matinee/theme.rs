//! A quiet neutral work surface. Default owns the original type and controls.
use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let color = |light, dark| Some(rgb(if is_dark() { dark } else { light }));
    let s = &mut t.style;
    let paper = color(0xffffff, 0x1d1d20);
    let rail = color(0xf8f8fa, 0x19191c);
    let ink = color(0x202126, 0xf1f1f4);

    s.canvas = paper;
    s.surface_canvas = paper;
    s.surface_panel = paper;
    s.surface_editor = paper;
    s.header = paper;
    s.surface_chrome = color(0xf0f0f3, 0x101012);
    s.surface_inset = color(0xe3e3e8, 0x29292e);
    s.agent_sidebar = rail;
    s.sidebar = rail;
    s.sidebar_text = ink;
    s.text = ink;
    s.text_muted = color(0x63646e, 0xb4b5bf);
    s.text_subtle = color(0x82838c, 0x94959e);
    s.divider = color(0xdedee4, 0x343439);
    s.user_bubble = color(0xffecee, 0x40252e);
    s.composer_edge = color(0xdddde4, 0x48484f);
    s.composer_focus = color(0xb6b6c1, 0x888893);
    s.chat_row_hover = color(0xeaeaf0, 0x343439);
    s.accent = color(0xcd324b, 0xd93654);
    s.accent_text = color(0xb62140, 0xff98a9);
    t.markdown.content_color = ink;
    t.markdown.link_color = s.accent_text;
    t.markdown.surface_background = paper;
}
