use super::*;
use crate::{
    file_bench::{
        engines::text::buffer::Buffer,
        engines::view::{EditorView, bind_keys, decoration::Block},
        tokens::Tokens,
        viewers::markdown::{
            MarkdownExtension,
            composition::FEATURES,
            core::{
                decorations::{self, DecorateCx},
                plans, presentation,
                state::PreviewState,
                syntax::Syntax,
            },
            style::MarkdownTheme,
        },
    },
    typography::Scale,
};
use core::prelude::v1::test;

#[test]
fn completed_tasks_wire_completed_decoration_color_onto_strikethrough() {
    let tokens = Tokens::get(true, Scale::Medium);
    let theme = MarkdownTheme::resolve(true, Scale::Medium);
    assert_eq!(
        theme.task.completed_decoration,
        tokens.md.task_completed_decoration_color
    );
    assert_ne!(
        theme.task.completed_color, theme.task.completed_decoration,
        "completed text colour and strikethrough decoration colour are distinct tokens"
    );

    let doc = Buffer::new("- [x] Done item\n- [ ] Open item\n");
    let syntax = Syntax::parse(&doc);
    let folds = Default::default();
    let compiled = plans::compile(&doc, &syntax, &folds, FEATURES);
    let rhythm = presentation::block_rhythm(&doc, &syntax, None);
    let preview = PreviewState::default();
    let decos = decorations::decorate(&DecorateCx {
        doc: &doc,
        syntax: &syntax,
        plans: &compiled,
        rhythm: &rhythm,
        theme: &theme,
        preview: &preview,
        live: true,
        features: FEATURES,
        assets: None,
        references: None,
        inline_preview: None,
    });
    let Block::Line {
        style: checked_line,
        ..
    } = &decos.blocks[0]
    else {
        panic!("expected line block for checked task");
    };
    assert_eq!(checked_line.text.color, theme.task.completed_color);
    assert!(
        !checked_line.strike,
        "generic text-colour strike is replaced by completed_decoration strike embed"
    );
    assert!(
        checked_line.embed.is_some(),
        "completed_decoration strike embed must be wired on checked task line"
    );

    let Block::Line {
        style: open_line, ..
    } = &decos.blocks[1]
    else {
        panic!("expected line block for open task");
    };
    assert!(!open_line.strike);
    assert!(open_line.embed.is_none());
}

#[gpui::test]
fn checked_task_draws_and_toggles_in_live_editor(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
        bind_keys(cx);
    });
    let (view, cx) = cx.add_window_view(|_, cx| {
        EditorView::new(
            "- [x] Ship release\n- [ ] Write docs\n",
            Box::new(MarkdownExtension::new(true, Scale::Medium)),
            cx,
        )
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update_in(cx, |v, w, cx| {
        v.run_command(&toggle_command(0), w, cx);
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update(cx, |v, _| {
        assert_eq!(v.text(), "- [ ] Ship release\n- [ ] Write docs\n");
    });
}

/// `toggles the parser's exact checkbox span`: wide and tab spacing and
/// a nested task toggle exactly their `[ ]` and back.
#[test]
fn a_toggle_flips_exactly_the_parsers_checkbox() {
    use crate::file_bench::{
        engines::text::state::EditorState, viewers::markdown::core::features::CommandCx,
    };
    for text in ["-   [ ] task", "-\t[ ] task", "- parent\n    - [ ] task"] {
        let mut state = EditorState::new(text);
        let line = state.doc.line_count() - 1;
        for expected in [text.replace("[ ]", "[x]"), text.to_owned()] {
            let syntax = Syntax::parse(&state.doc);
            let tr = FEATURE
                .command(
                    &toggle_command(line),
                    &CommandCx {
                        state: &state,
                        syntax: &syntax,
                        plans: &[],
                    },
                )
                .unwrap_or_else(|| panic!("{text:?}"));
            state.apply(tr);
            assert_eq!(state.doc.as_str(), expected);
        }
    }
}
