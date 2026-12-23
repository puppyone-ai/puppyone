//! Wrap the Default workspace with an independent panel. No tab or chat owns it.
use puppyone_ui::prelude::*;

const HONGGUO: u8 = 0;
const COLLAPSED: u8 = 1;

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
    let collapsed = cx.window_toggled(COLLAPSED);
    let hongguo = cx.window_toggled(HONGGUO);
    let site = |name, selected| {
        row()
            .items_center()
            .padding([5., 10., 5., 10.])
            .rounded(px(6.))
            .when(selected, |r| r.bg(c.chat_row_hover))
            .when(!selected, |r| {
                r.hover_bg(c.chat_row_hover)
                    .on_click(cx.actions().window_toggle(HONGGUO))
            })
            .child(
                text(name)
                    .font_weight(if selected { 600 } else { 450 })
                    .text_size(px(12.))
                    .text_color(if selected { c.text } else { c.text_muted }),
            )
    };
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
        .when(!collapsed, |r| {
            r.child(
                row()
                    .items_center()
                    .gap(px(2.))
                    .child(site("抖音", !hongguo))
                    .child(site("红果", hongguo)),
            )
        })
        .child(
            row()
                .items_center()
                .padding([5., 8., 5., 8.])
                .rounded(px(6.))
                .hover_bg(c.chat_row_hover)
                .on_click(cx.actions().window_toggle(COLLAPSED))
                .child(
                    text(if collapsed { "展开视频" } else { "收起" })
                        .text_size(px(12.))
                        .text_color(c.text_muted),
                ),
        );

    // Keep chat usable when the inspector opens or the window narrows.
    let stacked = cx.width() < if cx.sidebar_open() { 940. } else { 700. };
    let body = if stacked { column() } else { row() };
    let body = body
        .flex_1()
        .overflow_hidden()
        .child(div().flex_1().overflow_hidden().child(official::root(cx)))
        .when(!collapsed, |body| {
            let video = cx.panel(if hongguo { "hongguo" } else { "douyin" });
            if stacked {
                body.child(div().h(px(1.)).bg(c.divider))
                    .child(video.h(px((cx.height() * 0.36).min(360.))))
            } else {
                body.child(div().w(px(1.)).bg(c.divider)).child(
                    video
                        .resizable(px((cx.width() * 0.29).clamp(280., 440.)))
                        .max_w(px(cx.width() * 0.44)),
                )
            }
        });
    column()
        .size_full()
        .child(strip)
        .child(div().h(px(1.)).bg(c.divider))
        .child(body)
}
