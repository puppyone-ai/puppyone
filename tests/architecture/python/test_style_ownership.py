import unittest
from style_ownership import violations


class StyleOwnership(unittest.TestCase):
    def test_behavior_and_compact_type_are_independent(self):
        path = "desktop/ui/src/ui/appearance.rs"
        self.assertFalse(list(violations(path, "theme::set_compact_agent_type(self.agent_stage);")))
        self.assertTrue(list(violations(path, "theme::set_compact_agent_type(self.palette.group_by_path);")))
        self.assertTrue(list(violations("desktop/app/src/app/agent_bench/mod.rs",
                                        "if !cx.palette().group_by_path {return None;}")))

    def test_measurement_and_draw_share_header(self):
        for rel, valid in [("view", "height - metrics.header_height"),
                           ("pane", "bar.h(px(metrics.header_height))")]:
            path = f"desktop/app/src/features/agent_bench/{rel}.rs"
            self.assertFalse(list(violations(path, valid)))
            self.assertTrue(list(violations(path, valid.replace("metrics.header_height", "66."))))

    def test_drawer_after_test_function_and_module(self):
        path = "desktop/app/src/app/right_sidebar/context_drawer/mod.rs"
        source = """#[cfg(test)]
pub(super) fn test_only() { div().text_sm(); }
#[cfg(test)] mod tests { fn check() { div().text_sm(); } }
// div().text_sm()
fn render() { let help = ".text_sm()"; div().text_sm(); }"""
        errors = list(violations(path, source))
        self.assertEqual(len(errors), 1)
        self.assertIn(":5:", errors[0])

    def test_one_source_of_geometry_and_state(self):
        for name, code in [("rail", "visuals::sidebar().tile_size"),
                           ("card_row", "card.states.selected_text"),
                           ("customize", "visuals::spacing().group")]:
            self.assertTrue(list(violations(f"desktop/app/src/app/agent_sidebar/{name}.rs", code)))

    def test_headings_measure_and_paint_one_margin(self):
        base = "desktop/app/src/app/agent_sidebar/"
        for module in ("path_groups", "strategies"):
            path = base + module + ".rs"
            good = "let h = builder.group_heading_height();"
            self.assertFalse(list(violations(path, good)))
            self.assertTrue(list(violations(path, "SUBHEADING_HEIGHT + if flat { 8. } else { 0. }")))
            self.assertTrue(list(violations(path, good + "d.mt(px(visuals::spacing().normal))")))
        self.assertTrue(list(violations(base + "list.rs", "d.pt(px(8.))")))
        self.assertTrue(list(violations(base + "renderer.rs", "group_heading: None,")))

    def test_computer_cursor_has_one_meaning(self):
        path = "desktop/app/src/app/agent_sidebar/rail.rs"
        valid = "mark.busy(m.working(), id);"
        self.assertFalse(list(violations(path, valid)))
        for expr in ("m.connecting", "if badges { m.working() } else { m.connecting }"):
            self.assertTrue(list(violations(path, valid + f"mark.busy({expr}, id);")))

    def test_width_is_no_longer_an_intent_sentinel(self):
        for name in ("appearance", "command/pump"):
            path = "desktop/app/src/app/" + name + ".rs"
            self.assertFalse(list(violations(path, "p.explorer_width.unwrap_or_else(initial)")))
            for snippet in ("p.explorer_width == DEFAULT_EXPLORER_WIDTH",
                            "p.explorer_width != 320.", "320. == p.explorer_width"):
                self.assertTrue(list(violations(path, snippet)))

    def test_drawer_header_reads_resolved_skin(self):
        path = "desktop/app/src/app/right_sidebar/context_drawer/header.rs"
        self.assertFalse(list(violations(path, "let drawer = skin.resolve_drawer();")))
        self.assertTrue(list(violations(path, "let divider = visuals::components().sidebar.divider;")))

    def test_overview_style_literals_and_mechanical_geometry(self):
        path = "desktop/app/src/app/overview/grid.rs"
        for bad in ("row.gap(px(17.))", "row.gap_2()", "row.text_lg()", "row.bg(rgb(0xffffff))"):
            self.assertTrue(list(violations(path, bad)), bad)
        for good in ("row.gap(px(spacing.inline))", "room.max(1.)", "let t = 0.25;",
                     'let s = "row.gap(px(17.))"; // .text_lg()'):
            self.assertFalse(list(violations(path, good)), good)

    def test_drawer_and_home_paint_must_use_the_style(self):
        for rel in ("right_sidebar/context_drawer/preview_bar.rs", "right_sidebar/files_browser/views.rs",
                    "overview/grid.rs"):
            path = "desktop/app/src/app/" + rel
            for bad in ("theme::alpha(t.hover, 0.33)", "alpha(t.text, if t.dark { 0.5 } else { 0.8 })",
                        "theme::mix(\n a.text, a.canvas,\n0.43,\n)", "theme::fade(t.text, 0.7)"):
                self.assertTrue(list(violations(path, bad)), bad)
            for bad in ("icon.with_size(px(15.))", "row.h(px(38.))", "icon.stroke(1.5)", "mark.size(18.)"):
                self.assertTrue(list(violations(path, bad)), bad)
            for good in ("theme::alpha(t.hover, tint.hover).other(a, 1.)", "theme::alpha(t.hover, tint.hover)", "theme::alpha(bg, fade)",
                         "theme::fade(t.hover, 0.)", "// theme::alpha(t.hover, 0.33)"):
                self.assertFalse(list(violations(path, good)), good)

    def test_resolved_drawer_colours_keep_using_tint_roles(self):
        path = "desktop/ui/src/theme/drawer.rs"
        self.assertTrue(list(violations(path, "alpha(t.ink(), 0.3)")))
        self.assertFalse(list(violations(path, "alpha(t.ink(), tint.hover)")))

    def test_reading_scale_is_inherited_without_testing_a_style_id(self):
        path = "desktop/app/src/features/ui_templates/mod.rs"
        for bad in ('if creative::current(prefs) == "default" { apply(); }',
                    'if id == "paper" { apply(); }', 'visuals.conversation = Some(default_conversation_type());'):
            self.assertTrue(list(violations(path, f"fn selected_visuals() {{ {bad} }}")), bad)
        self.assertFalse(list(violations(path, 'fn selected_visuals() { bundle.appearance(dark).visuals.clone() }')))
