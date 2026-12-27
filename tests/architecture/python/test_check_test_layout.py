"""Unit tests for tools/check-test-layout.py."""
import importlib.util
from pathlib import Path
import unittest

TOOLS_DIR = Path(__file__).resolve().parents[3] / "tools"
SPEC = importlib.util.spec_from_file_location(
    "check_test_layout", TOOLS_DIR / "check-test-layout.py"
)
MOD = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MOD)


class CheckTestLayoutTests(unittest.TestCase):
    def setUp(self) -> None:
        self.contract = MOD.load_contract()

    def test_native_ui_checks_use_only_production_spans_and_narrow_server_entry_points(self):
        refs = [{"name": "ApiRequest", "line": 11}, {"name": "po_server_runtime", "line": 22}]
        source = {"path": "desktop/app/src/main.rs", "clientReferences": refs}
        def names(**overrides):
            return [key.rsplit(":", 1)[1] for key, _ in MOD.native_client_violations({**source, **overrides})]
        self.assertEqual(names(), ["ApiRequest", "po_server_runtime"])
        self.assertEqual(names(path="desktop/app/src/startup.rs"), ["ApiRequest"])
        self.assertEqual(names(path="mobile/bridge/src/places.rs", excluded=[{"start": 10, "end": 11}]),
                         ["po_server_runtime"])
        self.assertEqual(names(verificationOnly=True), [])
        self.assertEqual(names(path="client/src/cloud_access/account/mod.rs"), [])

    def test_accepts_properly_layered_tests_across_all_layers(self) -> None:
        index = {
            "files": [
                {
                    "path": "shared/rust/contracts/src/formats/markdown.rs",
                    "verificationOnly": False,
                    "modules": [],
                    "fileSignals": [],
                    "tests": [
                        {
                            "name": "parses_heading",
                            "modulePath": ["unit_tests"],
                            "attr": "test",
                            "ignored": False,
                            "features": [],
                            "signals": [],
                        }
                    ],
                },
                {
                    "path": "desktop/ui/src/ui/components/button.rs",
                    "verificationOnly": False,
                    "modules": [],
                    "fileSignals": [],
                    "tests": [
                        {
                            "name": "renders_disabled_state",
                            "modulePath": ["component_tests"],
                            "attr": "gpui::test",
                            "ignored": False,
                            "features": [],
                            "signals": ["gpui_test"],
                        }
                    ],
                },
                {
                    "path": "client/src/application/workspace/local.rs",
                    "verificationOnly": False,
                    "modules": [],
                    "fileSignals": [],
                    "tests": [
                        {
                            "name": "saves_atomically",
                            "modulePath": ["integration_tests"],
                            "attr": "test",
                            "ignored": False,
                            "features": [],
                            "signals": ["fs_io"],
                        }
                    ],
                },
                {
                    "path": "shared/rust/platform/src/platform/pdf.rs",
                    "verificationOnly": False,
                    "modules": [],
                    "fileSignals": [],
                    "tests": [
                        {
                            "name": "renders_pdf_page",
                            "modulePath": ["e2e_native_tests"],
                            "attr": "test",
                            "ignored": False,
                            "features": ["native-probes"],
                            "signals": ["native_engine"],
                        }
                    ],
                },
            ]
        }
        res = MOD.validate_layout(index, self.contract)
        self.assertTrue(res["passed"], res)
        self.assertEqual(
            res["stats"]["by_layer"],
            {"component": 1, "e2e_native": 1, "integration": 1, "unit": 1},
        )

    def test_rejects_unlayered_module_and_bare_ignore(self) -> None:
        index = {
            "files": [
                {
                    "path": "client/src/application/workspace/local.rs",
                    "verificationOnly": False,
                    "modules": [],
                    "fileSignals": [],
                    "tests": [
                        {
                            "name": "old_test",
                            "modulePath": ["tests"],
                            "attr": "test",
                            "ignored": True,
                            "features": [],
                            "signals": [],
                        }
                    ],
                }
            ]
        }
        res = MOD.validate_layout(index, self.contract)
        self.assertFalse(res["passed"])
        keys = {k for k, _ in res["new_violations"]}
        self.assertTrue(any(k.startswith("ignore:") for k in keys))
        self.assertTrue(any(k.startswith("layer:") for k in keys))

    def test_rejects_unit_test_with_fs_or_gpui_dependency(self) -> None:
        index = {
            "files": [
                {
                    "path": "shared/rust/contracts/src/formats/markdown.rs",
                    "verificationOnly": False,
                    "modules": [],
                    "fileSignals": [],
                    "tests": [
                        {
                            "name": "sneaky_fs_in_unit",
                            "modulePath": ["unit_tests"],
                            "attr": "test",
                            "ignored": False,
                            "features": [],
                            "signals": ["fs_io"],
                        },
                        {
                            "name": "sneaky_gpui_in_unit",
                            "modulePath": ["unit_tests"],
                            "attr": "gpui::test",
                            "ignored": False,
                            "features": [],
                            "signals": ["gpui_test"],
                        },
                    ],
                }
            ]
        }
        res = MOD.validate_layout(index, self.contract)
        self.assertFalse(res["passed"])
        self.assertEqual(len(res["new_violations"]), 2)

    def test_rejects_e2e_native_without_required_feature(self) -> None:
        index = {
            "files": [
                {
                    "path": "shared/rust/platform/src/platform/pdf.rs",
                    "verificationOnly": False,
                    "modules": [],
                    "fileSignals": [],
                    "tests": [
                        {
                            "name": "missing_feature",
                            "modulePath": ["e2e_native_tests"],
                            "attr": "test",
                            "ignored": False,
                            "features": [],
                            "signals": ["native_engine"],
                        }
                    ],
                }
            ]
        }
        res = MOD.validate_layout(index, self.contract)
        self.assertFalse(res["passed"])
        self.assertTrue(any(k.startswith("feature:") for k, _ in res["new_violations"]))

    def test_inherits_layer_and_feature_from_parent_mod_edge(self) -> None:
        index = {
            "files": [
                {
                    "path": "client/src/application/workspace/acceptance.rs",
                    "verificationOnly": True,
                    "modules": [],
                    "fileSignals": ["network"],
                    "tests": [
                        {
                            "name": "live_cloud_flow",
                            "modulePath": [],
                            "attr": "test",
                            "ignored": False,
                            "features": [],
                            "signals": ["network"],
                        }
                    ],
                },
                {
                    "path": "client/src/application/workspace/mod.rs",
                    "verificationOnly": False,
                    "modules": [
                        {
                            "path": "client/src/application/workspace/acceptance.rs",
                            "excluded": True,
                            "modName": "e2e_live_tests",
                            "features": ["live-tests"],
                        }
                    ],
                    "fileSignals": [],
                    "tests": [],
                },
            ]
        }
        res = MOD.validate_layout(index, self.contract)
        self.assertTrue(res["passed"], res)
        self.assertEqual(res["stats"]["by_layer"], {"e2e_live": 1})

    def test_inherits_layer_from_inline_path_wrapper_mod_names(self) -> None:
        index = {
            "files": [
                {
                    "path": "shared/rust/platform/src/platform/git/status_tests.rs",
                    "verificationOnly": True,
                    "modules": [],
                    "fileSignals": ["fs_io"],
                    "tests": [
                        {
                            "name": "parses_status",
                            "modulePath": [],
                            "attr": "test",
                            "ignored": False,
                            "features": [],
                            "signals": ["fs_io"],
                        }
                    ],
                },
                {
                    "path": "shared/rust/platform/src/platform/git.rs",
                    "verificationOnly": False,
                    "modules": [
                        {
                            "path": "shared/rust/platform/src/platform/git/status_tests.rs",
                            "excluded": True,
                            "modName": "status_tests",
                            "modNames": ["integration_tests", "status_tests"],
                            "features": [],
                        }
                    ],
                    "fileSignals": [],
                    "tests": [],
                },
            ]
        }
        res = MOD.validate_layout(index, self.contract)
        self.assertTrue(res["passed"], res)
        self.assertEqual(res["stats"]["by_layer"], {"integration": 1})

    def test_rejects_orphan_dedicated_test_file(self) -> None:
        index = {
            "files": [
                {
                    "path": "client/src/application/workspace/forgotten_tests.rs",
                    "verificationOnly": True,
                    "modules": [],
                    "fileSignals": [],
                    "tests": [],
                }
            ]
        }
        res = MOD.validate_layout(index, self.contract)
        self.assertFalse(res["passed"])
        self.assertEqual(res["new_violations"][0][0], "orphan:client/src/application/workspace/forgotten_tests.rs")



    def test_central_case_requires_a_complete_mount_chain_and_correct_feature(self):
        path = 'tests/regression/editor/native/po_platform/test.rs'
        module = dict(path=path, modNames=['e2e_native_tests'], features=[])
        root = dict(path='shared/rust/platform/src/lib.rs', modules=[module])
        suite = dict(path=path, verificationOnly=True, tests=[dict(name='case')])
        files = [root, suite]
        def check():
            return MOD.validate_layout(dict(files=files), self.contract)
        self.assertIn('feature:' + path + '::case', check()['all_violation_keys'])
        module['features'].append('native-probes')
        self.assertTrue(check()['passed'])
        root['path'] = 'shared/rust/platform/src/disconnected.rs'
        self.assertIn('orphan:' + path, check()['all_violation_keys'])
        root['path'] = 'shared/rust/platform/src/lib.rs'
        module['path'] = suite['path'] = path.replace('/native/', '/unit/')
        self.assertFalse(check()['passed'])


if __name__ == "__main__":
    unittest.main()
