use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let (paper, ink, muted, subtle, accent, bubble, code, _) = if is_dark() {
        (
            0x0e0e0e, 0xf0eee8, 0xaaa69e, 0x89857e, 0xff4b3e, 0x0e0e0e, 0xf0eee8, 0x0e0e0e,
        )
    } else {
        (
            0xf3f1eb, 0x111111, 0x615f57, 0x747169, 0xe5322d, 0xf3f1eb, 0x111111, 0xf3f1eb,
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
}
