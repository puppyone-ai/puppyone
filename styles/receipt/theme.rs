use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let (paper, ink, muted, subtle, accent, bubble, code, _) = if is_dark() {
        (
            0xece9e0, 0x282723, 0x69645d, 0x7f7a70, 0xb33a24, 0xece9e0, 0x282723, 0xf1e5a9,
        )
    } else {
        (
            0xfbfaf6, 0x282723, 0x69645d, 0x8c877d, 0xb33a24, 0xfbfaf6, 0x282723, 0xfff2b3,
        )
    };
    let s = &mut t.style;
    s.surface_canvas = Some(rgb(paper));
    s.surface_panel = Some(rgb(paper));
    s.surface_chrome = Some(rgb(paper));
    s.surface_editor = Some(rgb(paper));
    s.surface_inset = Some(rgb(code));
    s.canvas = Some(rgb(paper));
    s.header = Some(rgb(paper));
    s.text = Some(rgb(ink));
    s.text_muted = Some(rgb(muted));
    s.text_subtle = Some(rgb(subtle));
    s.accent = Some(rgb(accent));
    s.accent_text = Some(rgb(accent));
    s.user_bubble = Some(rgb(bubble));
    t.markdown.content_color = Some(rgb(ink));
    t.markdown.link_color = Some(rgb(accent));
    t.markdown.surface_background = Some(rgb(paper));
    s.surface_panel_raised = Some(rgb(0xfffcf1));
    s.surface_overlay = Some(rgb(0xfffcf1));
    s.text_inverse = Some(rgb(0xffffff));
}
