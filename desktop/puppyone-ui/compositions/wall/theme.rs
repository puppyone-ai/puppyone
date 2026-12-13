use po_ui_templates::theme::*;

pub fn theme(t: &mut Theme) {
    let (paper, ink, muted, subtle, accent, bubble, code, _) = if is_dark() {
        (
            0x14161a, 0xe7e9ec, 0x858b95, 0x5a606a, 0x6aa8ff, 0x23262c, 0x0e1013, 0x0e1013,
        )
    } else {
        (
            0xffffff, 0x15171a, 0x6b717b, 0x9ea4ad, 0x2f6fe4, 0xeef0f3, 0xf3f4f6, 0xffffff,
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
