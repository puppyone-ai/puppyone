use super::*;

#[gpui::test]
fn cursor_movement_rebuilds_zero_document_layer_blocks_and_zero_full_height_plans(
    cx: &mut TestAppContext,
) {
    let text = concat!(
        "# Heading Alpha\n\n",
        "First paragraph with **bold words**, *emphasis*, and $E = mc^2$ inline math.\n\n",
        "> [!note]+ Callout Title\n> Inside callout body\n\n",
        "```rust\nfn demo() -> i32 { 42 }\n```\n\n",
        "| k | v |\n| - | - |\n| 1 | 2 |\n\n",
        "Final prose line with `inline code`.\n",
    );
    let (view, cx) = setup(cx, text);
    view.update_in(cx, |v, _, cx| v.set_selection(Selection::cursor(0), cx));
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });

    let (rebuilds_before, full_plans_before) =
        view.read_with(cx, |v, _| (v.doc_layer_rebuilds(), v.height_map_stats().0));
    assert_eq!(rebuilds_before, 1);

    for chord in [
        "down", "down", "right", "right", "right", "down", "down", "up",
    ] {
        cx.simulate_keystrokes(chord);
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
    }

    let (rebuilds_after, full_plans_after) =
        view.read_with(cx, |v, _| (v.doc_layer_rebuilds(), v.height_map_stats().0));
    assert_eq!(
        rebuilds_after, rebuilds_before,
        "ArrowDown/ArrowRight MUST rebuild 0 Document-Layer decoration snapshots"
    );
    assert_eq!(
        full_plans_after, full_plans_before,
        "ArrowDown/ArrowRight MUST rebuild 0 full HeightMap plans"
    );
}

#[gpui::test]
fn typing_on_upper_line_preserves_paragraph_cache_hits_for_lines_below(cx: &mut TestAppContext) {
    let mut initial = String::from("editable first line\n\n");
    for idx in 0..12 {
        initial.push_str(&format!("unchanged prose line number {idx}\n\n"));
    }
    let (view, cx) = setup(cx, &initial);
    view.update_in(cx, |v, _, cx| v.set_selection(Selection::cursor(8), cx));
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });

    let (hits_before, misses_before) = view.read_with(cx, |v, _| v.paragraph_cache_stats());
    cx.simulate_input("X");
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    let (hits_after, misses_after) = view.read_with(cx, |v, _| v.paragraph_cache_stats());
    let new_hits = hits_after - hits_before;
    let new_misses = misses_after - misses_before;
    assert!(
        new_hits >= 10,
        "unchanged lines below edit should hit ParagraphCache (new_hits={new_hits}, new_misses={new_misses})"
    );
    assert!(
        new_misses <= 2,
        "only the edited line should miss ParagraphCache, got new_misses={new_misses}"
    );
}

#[gpui::test]
fn block_id_remains_stable_across_prefix_edits_and_reuses_unchanged_widget_rc(
    cx: &mut TestAppContext,
) {
    use crate::file_bench::engines::view::decoration::Block;
    use std::rc::Rc;

    let text = "header line\n\n$$\na = 1\n$$\n\n```rust\nlet x = 1;\n```\n";
    let (view, cx) = setup(cx, text);
    view.update_in(cx, |v, _, cx| v.set_selection(Selection::cursor(0), cx));
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });

    let before_widgets: Vec<_> = view.update(cx, |v, _| {
        v.decorations()
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Widget { id, widget, .. } => Some((id.raw(), Rc::clone(widget))),
                Block::Line { .. } => None,
            })
            .collect()
    });
    assert_eq!(before_widgets.len(), 2);

    // Edit line 0 above both block widgets.
    cx.simulate_input("updated ");
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });

    let after_widgets: Vec<_> = view.update(cx, |v, _| {
        v.decorations()
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Widget { id, widget, .. } => Some((id.raw(), Rc::clone(widget))),
                Block::Line { .. } => None,
            })
            .collect()
    });
    assert_eq!(after_widgets.len(), 2);
    assert_eq!(
        before_widgets[0].0, after_widgets[0].0,
        "MathBlock BlockId must stay stable"
    );
    assert_eq!(
        before_widgets[1].0, after_widgets[1].0,
        "CodeBlock BlockId must stay stable"
    );
}

#[gpui::test]
fn panicking_features_fall_back_to_visible_source_and_log_once(cx: &mut TestAppContext) {
    use crate::file_bench::viewers::markdown::{
        core::{
            decorations::{BlockDecoration, LineDecoration},
            features::{
                CommandCx, CompileCx, FEATURE_PANIC_EVENT, Features, MarkdownFeature,
                WidgetFactoryCx,
            },
            plans::{BlockEmbed, Plan, Presentation},
            state::PreviewState,
            syntax::{Element, Kind},
        },
        features::math,
    };
    use crate::file_bench::{
        engines::text::state::{EditorState, Transaction},
        engines::view::{
            command::Command,
            decoration::Block,
            widget::{BlockWidget, WidgetCx},
        },
    };
    use std::rc::Rc;

    struct PanicElement;
    impl MarkdownFeature for PanicElement {
        fn id(&self) -> &'static str {
            "test-panic-element"
        }
        fn semantic_kinds(&self) -> &'static [Kind] {
            &[Kind::Rule]
        }
        fn compile_element(&self, _: usize, _: &Element, _: &CompileCx) -> Option<Plan> {
            panic!("boom in compile_element");
        }
    }

    struct PanicBlocks;
    impl MarkdownFeature for PanicBlocks {
        fn id(&self) -> &'static str {
            "test-panic-blocks"
        }
        fn compile_blocks(&self, cx: &CompileCx, out: &mut Vec<Plan>) {
            let line = cx.doc.line_range(0);
            out.push(Plan {
                element: None,
                source: line.clone(),
                presentation: Presentation::BlockAtom(BlockEmbed::new("test-panic-blocks", 1usize)),
                delete_units: Vec::new(),
            });
            panic!("boom in compile_blocks");
        }
    }

    struct PanicWidget;
    impl MarkdownFeature for PanicWidget {
        fn id(&self) -> &'static str {
            "test-panic-widget"
        }
        fn compile_blocks(&self, cx: &CompileCx, out: &mut Vec<Plan>) {
            for line in 0..cx.doc.line_count() {
                if cx.doc.line_cow(line) == ":::panic" {
                    let range = cx.doc.line_range(line);
                    out.push(Plan {
                        element: None,
                        source: range.clone(),
                        presentation: Presentation::BlockAtom(BlockEmbed::new(
                            "test-panic-widget",
                            range,
                        )),
                        delete_units: Vec::new(),
                    });
                }
            }
        }
        fn block_widget(&self, _: &BlockEmbed, _: &WidgetFactoryCx) -> Option<Rc<dyn BlockWidget>> {
            panic!("boom in block_widget");
        }
        fn decorate_block(&self, embed: &BlockEmbed, cx: &mut BlockDecoration) {
            if let Some(range) = embed.model::<std::ops::Range<usize>>() {
                cx.atomic(range.clone());
            }
        }
    }

    struct PanicRenderWidget;
    impl BlockWidget for PanicRenderWidget {
        fn render(
            &self,
            _: &mut WidgetCx,
        ) -> crate::file_bench::engines::view::widget::BlockLayout {
            panic!("boom in BlockWidget::render");
        }
    }

    struct PanicHooks;
    impl MarkdownFeature for PanicHooks {
        fn id(&self) -> &'static str {
            "test-panic-hooks"
        }
        fn recognize_inline(&self, _line_start: usize, line_text: &str, out: &mut Vec<Element>) {
            if line_text.contains("bad-bounds") {
                // Deliberately emit an out-of-bounds span; `Syntax` clamps it (`TA-33`).
                out.push(Element::new(
                    Kind::FeatureInline("bad"),
                    999_999..1_000_005,
                    Vec::new(),
                    None,
                ));
            }
        }
        fn compile_blocks(&self, cx: &CompileCx, out: &mut Vec<Plan>) {
            for line in 0..cx.doc.line_count() {
                if cx.doc.line_cow(line) == ":::panic-render" {
                    let range = cx.doc.line_range(line);
                    out.push(Plan {
                        element: None,
                        source: range.clone(),
                        presentation: Presentation::BlockAtom(BlockEmbed::new(
                            "test-panic-hooks",
                            range,
                        )),
                        delete_units: Vec::new(),
                    });
                }
            }
        }
        fn block_widget(&self, _: &BlockEmbed, _: &WidgetFactoryCx) -> Option<Rc<dyn BlockWidget>> {
            Some(Rc::new(PanicRenderWidget))
        }
        fn decorate_block(&self, _: &BlockEmbed, _: &mut BlockDecoration) {
            panic!("boom in decorate_block");
        }
        fn decorate_line(&self, d: &mut LineDecoration) {
            if d.doc.slice_cow(d.range.clone()).contains("panic-line") {
                panic!("boom in decorate_line");
            }
        }
        fn view_command(
            &self,
            cmd: &Command,
            _: &mut PreviewState,
            _: &EditorState,
        ) -> Option<Transaction> {
            if cmd.payload::<&'static str>() == Some(&"panic-view") {
                panic!("boom in view_command");
            }
            None
        }
        fn command(&self, _: &Command, _: &CommandCx) -> Option<Transaction> {
            panic!("boom in command");
        }
    }

    static PANIC_ELEMENT: PanicElement = PanicElement;
    static PANIC_BLOCKS: PanicBlocks = PanicBlocks;
    static PANIC_WIDGET: PanicWidget = PanicWidget;
    static PANIC_HOOKS: PanicHooks = PanicHooks;
    static TEST_FEATURES: Features = &[
        &PANIC_ELEMENT,
        &PANIC_BLOCKS,
        &PANIC_WIDGET,
        &PANIC_HOOKS,
        &math::FEATURE,
        &task::FEATURE,
    ];

    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
        bind_keys(cx);
    });
    let text = concat!(
        "---\n\n",
        ":::panic\n\n",
        ":::panic-render\n\n",
        "panic-line and bad-bounds\n\n",
        "$$\nE = mc^2\n$$\n\n",
        "- [ ] healthy\n",
    );
    let (view, cx) = cx.add_window_view(move |_, cx| {
        let mut md = MarkdownExtension::new(true, Scale::Medium);
        md.test_features = Some(TEST_FEATURES);
        EditorView::new(text, Box::new(md), cx)
    });
    view.update_in(cx, |v, w, cx| {
        v.focus(w, cx);
        v.set_selection(Selection::cursor(text.len()), cx);
        // Panicking `view_command` and `command` must be isolated (`TA-33`).
        v.run_command(&Command::new("test-panic-hooks", "panic-view"), w, cx);
        v.run_command(&Command::new("test-panic-hooks", "panic-cmd"), w, cx);
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });

    view.update(cx, |v, _| {
        let decos = v.decorations();
        let widgets: Vec<_> = decos
            .blocks
            .iter()
            .filter_map(|b| match b {
                Block::Widget { lines, .. } => Some(lines.clone()),
                Block::Line { .. } => None,
            })
            .collect();
        // `:::panic-render` mounts its widget (which falls back safely during `render`)
        // alongside the healthy math widget `8..11`.
        assert_eq!(widgets, vec![4..5, 8..11]);
        let panic_line = v.state().doc.line_range(2);
        assert!(
            !decos
                .hidden
                .iter()
                .any(|h| h.start < panic_line.end && panic_line.start < h.end),
            ":::panic line must remain visible source: {:?}",
            decos.hidden
        );
    });

    let task_offset = text.find("- [ ] healthy").unwrap();
    view.update_in(cx, |v, w, cx| {
        let task_line = v.state().doc.line_index(task_offset);
        v.run_command(&task::toggle_command(task_line), w, cx);
    });
    cx.simulate_input("!");
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    view.update(cx, |v, _| {
        assert!(v.text().contains("- [x] healthy"));
    });

    let events = crate::platform::diagnostics::recorded(FEATURE_PANIC_EVENT);
    for (id, stage) in [
        ("test-panic-element", "compile_element"),
        ("test-panic-blocks", "compile_blocks"),
        ("test-panic-widget", "block_widget"),
    ] {
        let matching: Vec<_> = events
            .iter()
            .filter(|e| e["fields"]["feature"] == id && e["fields"]["stage"] == stage)
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "feature {id}/{stage} should be logged once per session, got {matching:?}"
        );
    }
}

/// Deferred suffix tail splitting (`Parsed::tail`) and deferred inline
/// decoration byte shifting (`Decorations::deferred`) must stay bit-for-bit
/// equivalent to a full fresh parse + compile + decorate across repeated
/// typing, IME composition, newline edits, forward/backward jumps, unclosed
/// fences, and full materialisation (`TA-81`).
#[test]
fn deferred_tail_and_deferred_byte_shift_match_full_pipeline_across_edits() {
    use crate::file_bench::{
        engines::text::state::{EditorState, UserEvent},
        engines::view::extension::EditorExtension,
        viewers::markdown::{
            composition::FEATURES,
            core::{plans, syntax::Syntax},
        },
    };

    let mut ext = MarkdownExtension::new(true, Scale::Medium);
    let mut state = EditorState::new(&sectioned_document(40));

    // Initial full build.
    let _ = ext.decorate_document(&state, true);

    // 1. Typing & IME cycle in Section 15 (middle): detaches tail and defers byte shift.
    let mut pos = state.doc.as_str().find("Paragraph 15 with").unwrap() + "Paragraph 15 ".len();
    for ch in ["a", "b", "c"] {
        apply_markdown_edit(&mut ext, &mut state, pos..pos, ch, UserEvent::Input);
        pos += ch.len();
        let doc_rc = ext.decorate_document(&state, true);
        assert!(
            doc_rc.has_deferred_shift(),
            "typing must use deferred suffix byte shift"
        );
        drop(doc_rc);
    }
    assert!(
        ext.cache.borrow().parsed.as_ref().unwrap().tail.is_some(),
        "repeated middle edits must retain detached suffix tail"
    );
    // IME preedit -> multi-byte CJK commit.
    let ime_start = pos;
    let mut ime_end = pos;
    for s in ["n", "ni", "nihao", "你好"] {
        apply_markdown_edit(
            &mut ext,
            &mut state,
            ime_start..ime_end,
            s,
            UserEvent::Compose,
        );
        ime_end = ime_start + s.len();
        assert_matches_full_pipeline(&ext, &state, &format!("ime-{s}"));
    }

    // 2. Insert and delete a newline in Section 15 (tests line_delta != 0 with detached tail).
    apply_markdown_edit(
        &mut ext,
        &mut state,
        ime_end..ime_end,
        "\nSecond line",
        UserEvent::Input,
    );
    assert_matches_full_pipeline(&ext, &state, "newline-insert");
    apply_markdown_edit(
        &mut ext,
        &mut state,
        ime_end..ime_end + "\nSecond line".len(),
        "",
        UserEvent::Delete,
    );
    assert_matches_full_pipeline(&ext, &state, "newline-delete");

    // 3. Jump forward into the detached tail (Section 30) and edit.
    let fwd = state.doc.as_str().find("Paragraph 30 with").unwrap() + "Paragraph 30 ".len();
    apply_markdown_edit(&mut ext, &mut state, fwd..fwd, "FORWARD ", UserEvent::Input);
    assert_matches_full_pipeline(&ext, &state, "jump-forward");

    // 4. Jump backward before the deferred split (Section 3) and edit.
    let bwd = state.doc.as_str().find("Paragraph 3 with").unwrap() + "Paragraph 3 ".len();
    apply_markdown_edit(&mut ext, &mut state, bwd..bwd, "BACK ", UserEvent::Input);
    assert_matches_full_pipeline(&ext, &state, "jump-backward");

    // 5. Type an unclosed fence inside prefix (must gracefully materialise tail, never duplicate it).
    let fence_pos = state.doc.as_str().find("Paragraph 5 with").unwrap();
    apply_markdown_edit(
        &mut ext,
        &mut state,
        fence_pos..fence_pos,
        "```rust\n",
        UserEvent::Input,
    );
    assert_matches_full_pipeline(&ext, &state, "unclosed-fence");
    apply_markdown_edit(
        &mut ext,
        &mut state,
        fence_pos..fence_pos + "```rust\n".len(),
        "",
        UserEvent::Delete,
    );
    assert_matches_full_pipeline(&ext, &state, "remove-unclosed-fence");

    // 6. Full syntax & plans equivalence after materialisation via `parse()`.
    let (syn, pl) = ext.parse(&state);
    let expected_syn = Syntax::parse_with(&state.doc, FEATURES);
    let expected_pl = plans::compile(&state.doc, &expected_syn, &ext.preview.features, FEATURES);
    assert_eq!(
        *syn, expected_syn,
        "materialised Syntax must equal fresh parse"
    );
    assert_eq!(pl.len(), expected_pl.len(), "materialised Plan count");
    let mut refreshed_pl = (*pl).clone();
    plans::refresh_shifted_block_plans(
        &state.doc,
        &syn,
        &ext.preview.features,
        FEATURES,
        &mut refreshed_pl,
        0..state.doc.len(),
    );
    assert_eq!(
        refreshed_pl, expected_pl,
        "materialised Plans after shifted-block refresh must equal fresh compile"
    );
}
