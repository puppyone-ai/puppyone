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
