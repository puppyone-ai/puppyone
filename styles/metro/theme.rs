use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let (paper, ink, muted, subtle, accent, bubble, code, _) = if is_dark() {
        (
            0x17181c, 0xe9e9ea, 0x8b8d94, 0x5c5f66, 0x8e73ff, 0x2a2540, 0x111215, 0x17181c,
        )
    } else {
        (
            0xffffff, 0x1d1c1a, 0x7a766e, 0xa8a49b, 0x7a5af8, 0xefebff, 0xf6f4f0, 0xffffff,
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
