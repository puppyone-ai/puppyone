use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let (paper, ink, muted, subtle, accent, bubble, code, _) = if is_dark() {
        (
            0x181818, 0xededed, 0x8e8e8e, 0x5e5e5e, 0x6aa8ff, 0x262626, 0x121212, 0x181818,
        )
    } else {
        (
            0xffffff, 0x22211f, 0x77736c, 0xa6a29a, 0x3b6fe0, 0xf0eeea, 0xf5f4f1, 0xffffff,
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
