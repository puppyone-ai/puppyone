//! A small, optional projection of the current computer's visible sessions.
//! Everything below the strip, including the split, belongs to Default.
use puppyone_ui::prelude::*;

const GUIDE: u8 = 0;

pub fn view(cx: &Ui) -> View {
    let c = cx.colors();
    let wide = cx.width() >= 680.;
    let waiting = cx.sessions().filter(|s| s.state() == State::Waiting);
    let unread = cx.sessions().filter(|s| s.state() == State::Unread);
    let running = cx.sessions().filter(|s| s.is_running()).count();
    // A question or approval takes priority over unread results. A session
    // mark is not a turn-completion event. Never navigate without a click.
    let next = waiting.chain(unread).next();
    let cue = if let Some(chat) = next {
        let (label, ink, tint) = match (chat.state(), cx.is_dark()) {
            (State::Waiting, true) => ("等你回复", 0xffcf8b, 0x49321b),
            (State::Waiting, false) => ("等你回复", 0x884300, 0xffedd2),
            (_, true) => ("有新消息", 0xa8d4ff, 0x193550),
            (_, false) => ("有新消息", 0x1458a2, 0xe6f1ff),
        };
        let title = if wide {
            let name = chat
                .title()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            format!("{label}   {name}  →")
        } else {
            format!("{label}  →")
        };
        row()
            .items_center()
            .padding([3., 9., 3., 9.])
            .rounded(px(7.))
            .bg(rgb(tint))
            .hover_bg(c.chat_row_hover)
            .on_click(cx.actions().open_chat(chat.id()))
            .child(
                text(title)
                    .text_size(px(12.))
                    .text_color(rgb(ink))
                    .line_clamp(1),
            )
    } else {
        row()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .w(px(6.))
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(if running > 0 { c.success } else { c.ink_faint }),
            )
            .child(
                text(if running == 0 {
                    "暂无运行任务".into()
                } else {
                    format!("{running} 个会话运行中")
                })
                .text_size(px(12.))
                .text_color(c.text_muted),
            )
    };
    let guide = cx.toggled(GUIDE);
    // A custom root occupies the full window, including the macOS title bar.
    let inset = if cfg!(target_os = "macos") { 94. } else { 14. };
    let strip = row()
        .items_center()
        .gap(px(if wide { 12. } else { 6. }))
        .h(px(48.))
        .padding([0., 12., 0., inset])
        .bg(c.surface_chrome)
        .child(
            text("▶")
                .text_size(px(12.))
                .text_color(rgb(if cx.is_dark() { 0xff8b66 } else { 0xcb4920 })),
        )
        .when(wide, |r| {
            r.child(
                text("Matinee")
                    .font_weight(650)
                    .text_size(px(13.))
                    .text_color(c.text),
            )
            .child(div().w(px(1.)).h(px(13.)).bg(c.divider))
        })
        .child(row().items_center().flex_1().overflow_hidden().child(cue))
        .child(
            row()
                .padding([4., 8., 4., 8.])
                .rounded(px(6.))
                .hover_bg(c.chat_row_hover)
                .on_click(cx.actions().toggle(GUIDE))
                .child(
                    text(if guide {
                        "收起指引  ↑"
                    } else {
                        "如何开播  ↓"
                    })
                    .text_size(px(12.))
                    .text_color(c.text),
                ),
        );
    column()
        .size_full()
        .child(strip)
        .when(guide, |root| {
            root.child(
                column()
                    .bg(c.surface_chrome)
                    .gap(px(4.))
                    .padding([0., 16., 12., 16.])
                    .child(text("在聊天标题栏选择「左右分屏」，在右侧空白页点「添加面板」。")
                        .text_size(px(13.)).text_color(c.text).line_clamp(2))
                    .child(text("选 matinee / hongguo（红果短剧）或 matinee / douyin（抖音），核对网址后允许加载。")
                        .text_size(px(12.)).text_color(c.text_muted).line_clamp(3))
            )
        })
        .child(div().h(px(1.)).bg(c.divider))
        .child(div().flex_1().overflow_hidden().child(official::root(cx)))
}
