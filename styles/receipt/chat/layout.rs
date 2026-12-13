use puppyone_ui::prelude::*;

fn barcode(id: SessionId) -> View {
    let mut number = id.0;
    let bars = (0..52).map(|_| {
        number = number.wrapping_mul(6364136223846793005).wrapping_add(1);
        div().w(px((1 + (number >> 62)) as f32)).bg(rgb(0x26251f))
    });
    column()
        .items_center()
        .gap(px(4.))
        .child(row().h(px(34.)).gap(px(1.)).children(bars))
        .child(
            text(format!("#{:04}", id.0 % 10000))
                .text_size(px(11.))
                .text_color(rgb(0x746e63)),
        )
}

pub fn view(cx: &Ui, id: SessionId) -> View {
    let dark = cx.is_dark();
    let bg = rgb(if dark { 0x1b1a18 } else { 0xd8d2c6 });
    let paper = rgb(if dark { 0xece9e0 } else { 0xfbfaf6 });
    let pad = rgb(if dark { 0xf1e5a9 } else { 0xfff2b3 });
    let active = cx.sessions().find(|s| s.id() == id);
    let wide = cx.width() >= 850. && cx.height() >= 480.;
    let tape_width = (cx.width() * 0.35625).clamp(280., 456.);
    let stream = cx
        .chat_stream(id)
        .when(wide, |v| v.compact())
        .column_width(px(480.))
        .gutter(px(if wide { 24. } else { 12. }))
        .flex_1();
    let body = if wide {
        let rule = || div().h(px(1.)).bg(rgba(0x26251f55));
        let printer = column()
            .h(px(34.))
            .rounded(px(9.))
            .padding([21., 16., 9., 16.])
            .gradient(rgb(0x3a3936), rgb(0x242321))
            .shadow(drop_shadow(0., 6., 16., rgba(0x00000044)))
            .child(div().h(px(4.)).bg(rgb(0x0d0d0c)).rounded(px(2.)));
        let title = active.map_or("PuppyOne".into(), |s| s.title().to_uppercase());
        let head = column()
            .gap(px(5.))
            .padding([16., 24., 0., 24.])
            .child(text("PUPPYONE").bold().text_center().text_size(px(12.)))
            .child(
                text(active.map_or("Chats", |s| s.project()))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(rgb(0x7f7a70))
                    .mb(px(9.)),
            )
            .child(text(title).font_weight(700).text_size(px(14.)))
            .child(rule());
        let receipt = column()
            .bg(paper)
            .flex_1()
            .font_family("Menlo")
            .text_color(rgb(0x26251f))
            .shadow(drop_shadow(0., 12., 23., rgba(0x00000030)))
            .when(cx.height() > 580., |d| d.child(head))
            .child(stream)
            .when(cx.height() > 645., |d| {
                d.child(
                    column()
                        .gap(px(8.))
                        .padding([0., 24., 12., 24.])
                        .child(rule())
                        .child(barcode(id)),
                )
            })
            .child(
                polyline(
                    (0..=84).map(|i| [i as f32 / 84., if i % 2 == 0 { 1. } else { 0.36 }]),
                    px(6.),
                    bg,
                )
                .h(px(7.)),
            );
        let tape = column()
            .w(px(tape_width))
            .child(printer)
            .child(column().flex_1().padding([0., 18., 0., 18.]).child(receipt));
        let mut note = column()
            .flex_1()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(pad)
            .shadow(drop_shadow(0., 12., 30., rgba(0x00000033)));
        for n in 1..=19 {
            let y = n as f32 / 20.;
            note = note.child(polyline([[0., y], [1., y]], 1., rgba(0x585c8c33)).backdrop());
        }
        note = note
            .child(polyline([[0.11, 0.], [0.11, 1.]], 1., rgba(0xc9361f55)).backdrop())
            .child(div().h(px(26.)).bg(rgb(0xb53f28)))
            .child(
                cx.composer(id)
                    .flex_1()
                    .text_size(px(19.))
                    .line_height(px(30.)),
            );
        row()
            .padding([
                4.,
                (cx.width() * 0.025).min(32.),
                (cx.height() * 0.05).min(40.),
                0.,
            ])
            .gap(px(if cx.width() >= 1150. { 70. } else { 20. }))
            .child(
                column()
                    .w(px(tape_width))
                    .padding([0., 0., (cx.height() * 0.16).min(128.), 0.])
                    .child(tape.flex_1()),
            )
            .child(column().padding([48., 0., 0., 0.]).flex_1().child(note))
    } else {
        column()
            .bg(paper)
            .child(stream)
            .child(cx.composer(id).bg(pad))
    };
    column()
        .size_full()
        .bg(bg)
        .child(cx.task_bar(id))
        .child(cx.status_region(id))
        .child(body.flex_1())
}
