//! A slim, draggable toolbar and an independent video pane around Default.
use puppyone_ui::prelude::*;

const HONGGUO: u8 = 0;
const COLLAPSED: u8 = 1;
const BAR: f32 = 48.;

fn mark() -> View {
    row()
        .items_center()
        .gap(px(2.5))
        .children([10., 19., 14., 8.].map(|height| {
            div()
                .w(px(3.))
                .h(px(height))
                .rounded(px(2.))
                .bg(rgb(0xf25464))
        }))
}

fn channel(cx: &Ui, name: &str, selected: bool, compact: bool) -> View {
    let c = cx.colors();
    row()
        .h(px(26.))
        .items_center()
        .justify_center()
        .gap(px(6.))
        .padding([
            0.,
            if compact { 8. } else { 13. },
            0.,
            if compact { 8. } else { 13. },
        ])
        .rounded(px(7.))
        .when(selected, |v| v.bg(c.text))
        .when(!selected, |v| {
            v.hover_bg(c.chat_row_hover)
                .on_click(cx.actions().window_toggle(HONGGUO))
        })
        .when(selected && !compact, |v| {
            v.child(
                div()
                    .w(px(6.))
                    .h(px(6.))
                    .rounded(px(3.))
                    .bg(rgb(if cx.is_dark() { 0xeb3c58 } else { 0xff6679 })),
            )
        })
        .child(
            text(name)
                .text_size(px(12.))
                .font_weight(if selected { 600 } else { 500 })
                .text_color(if selected { c.canvas } else { c.text_muted }),
        )
}

fn fold(cx: &Ui, closed: bool, compact: bool) -> View {
    let c = cx.colors();
    let outline = [
        [0.17, 0.13],
        [0.83, 0.13],
        [0.94, 0.23],
        [0.94, 0.77],
        [0.83, 0.87],
        [0.17, 0.87],
        [0.06, 0.77],
        [0.06, 0.23],
        [0.17, 0.13],
    ];
    let icon = div()
        .w(px(16.))
        .h(px(16.))
        .child(polyline(outline, 1.4, c.text_muted).backdrop())
        .child(polyline([[0.62, 0.15], [0.62, 0.85]], 1.3, c.text_muted).backdrop())
        .when(!closed, |d| {
            d.child(polyline([[0.78, 0.24], [0.78, 0.76]], 2., c.text_muted).backdrop())
        });
    row()
        .h(px(30.))
        .items_center()
        .gap(px(6.))
        .padding([0., 8., 0., 8.])
        .rounded(px(7.))
        .hover_bg(c.chat_row_hover)
        .on_click(cx.actions().window_toggle(COLLAPSED))
        .child(icon)
        .when(!compact || closed, |r| {
            r.child(
                text(if closed { "展开视频" } else { "收起" })
                    .text_size(px(12.))
                    .text_color(c.text_muted),
            )
        })
}

fn toolbar(cx: &Ui, closed: bool, hongguo: bool) -> View {
    let c = cx.colors();
    let compact = cx.width() < 680.;
    let inset = if cfg!(target_os = "macos") { 94. } else { 16. };
    let next = [State::Waiting, State::Unread]
        .into_iter()
        .find_map(|state| cx.sessions().find(|s| s.state() == state));
    let running = cx.sessions().filter(|s| s.is_running()).count();

    // Only the passive area handles window drags. Buttons remain siblings.
    let title = row()
        .flex_1()
        .h(px(BAR))
        .items_center()
        .gap(px(8.))
        .padding([0., 0., 0., inset])
        .overflow_hidden()
        .window_drag()
        .when(cx.width() >= 415., |r| {
            r.child(mark()).child(
                text("Matinee")
                    .text_size(px(15.))
                    .font_weight(670)
                    .text_color(c.text),
            )
        })
        .when(!compact && running > 0, |r| {
            r.child(div().w(px(1.)).h(px(13.)).bg(c.divider)).child(
                text(format!("{running} 个会话运行中"))
                    .text_color(c.text_muted)
                    .text_size(px(12.)),
            )
        });
    let mut bar = row()
        .h(px(BAR))
        .items_center()
        .gap(px(8.))
        .padding([0., 10., 0., 0.])
        .child(title);
    if let Some(chat) = next {
        let label = if chat.state() == State::Waiting {
            "等你回复"
        } else {
            "新消息"
        };
        let name = chat
            .title()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let cue = row()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .rounded(px(8.))
            .padding([0., 9., 0., 9.])
            .bg(c.user_bubble)
            .hover_bg(c.chat_row_hover)
            .on_click(cx.actions().open_chat(chat.id()))
            .child(
                text(label)
                    .font_weight(600)
                    .text_size(px(12.))
                    .text_color(c.accent_text),
            )
            .when(!compact && !name.is_empty(), |r| {
                r.child(
                    text(name)
                        .text_size(px(12.))
                        .text_color(c.text)
                        .line_clamp(1)
                        .max_w(px((cx.width() * 0.16).min(210.))),
                )
            })
            .child(text("→").text_size(px(13.)).text_color(c.accent_text));
        bar = bar.child(cue);
    }
    bar.when(!closed, |r| {
        r.child(
            row()
                .items_center()
                .p(px(3.))
                .gap(px(2.))
                .rounded(px(10.))
                .bg(c.surface_inset)
                .child(channel(cx, "抖音", !hongguo, compact))
                .child(channel(
                    cx,
                    if compact { "红果" } else { "红果短剧" },
                    hongguo,
                    compact,
                )),
        )
    })
    .child(fold(cx, closed, compact))
}

pub fn view(cx: &Ui) -> View {
    let c = cx.colors();
    let closed = cx.window_toggled(COLLAPSED);
    let hongguo = cx.window_toggled(HONGGUO);
    // Ui::width already excludes the open context drawer.
    let reserve = 422.
        + if cx.sidebar_open() {
            official::panes::DEFAULT_AGENT_WIDTH
        } else {
            0.
        };
    let available = cx.width() - reserve;
    let stacked = available < 280.;
    let edge = if cx.width() < 680. { 6. } else { 9. };
    let pane = |v: View| {
        v.overflow_hidden()
            .rounded(px(12.))
            .border(1., c.divider)
            .bg(c.canvas)
    };
    let body = if stacked { column() } else { row() };
    let body = body
        .flex_1()
        .gap(px(edge))
        .padding([0., edge, edge, edge])
        .overflow_hidden()
        .child(pane(div().flex_1().child(official::root(cx))))
        .when(!closed, |r| {
            let video = pane(cx.panel(if hongguo { "hongguo" } else { "douyin" }));
            if stacked {
                r.child(video.h(px((cx.height() * 0.36).min(360.))))
            } else {
                r.child(
                    video
                        .resizable(px((cx.width() * 0.29).clamp(280., 440.).min(available)))
                        .max_w(px(available.min(cx.width() * 0.44))),
                )
            }
        });
    column()
        .size_full()
        .bg(c.surface_chrome)
        .child(toolbar(cx, closed, hongguo))
        .child(body)
}
