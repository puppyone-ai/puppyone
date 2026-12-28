"""Unit tests for tools/check-provider-names.py."""
import importlib.util
from pathlib import Path
import tempfile
import unittest

TOOLS_DIR = Path(__file__).resolve().parents[3] / "tools"
SPEC = importlib.util.spec_from_file_location(
    "check_provider_names", TOOLS_DIR / "check-provider-names.py"
)
MOD = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MOD)


class CheckProviderNamesTests(unittest.TestCase):
    def scan(self, files: dict[str, str]) -> list[str]:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel, text in files.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            return MOD.scan(root)

    def test_the_provider_layer_may_name_products(self) -> None:
        self.assertEqual(
            self.scan({"src/agent/runtimes/codex/spec.rs": 'pub const ID: &str = "codex";\n'}),
            [],
        )

    def test_names_in_code_and_exact_everyday_literals_are_reported(self) -> None:
        found = self.scan(
            {
                "src/features/picker.rs": (
                    'pub fn a() -> &\'static str { "codex" }\n'
                    "pub fn b() { CodexStandby::new(); }\n"
                    'pub fn c() -> &\'static str { "cursor" }\n'
                    "pub fn d() { let cursor = 1; let pi = 3.14; }\n"
                )
            }
        )
        self.assertEqual(
            found,
            [
                "src/features/picker.rs:1: codex",
                "src/features/picker.rs:2: Codex",
                'src/features/picker.rs:3: "cursor"',
            ],
        )

    def test_comments_tests_and_dev_capture_code_are_exempt(self) -> None:
        found = self.scan(
            {
                "src/features/mod.rs": (
                    "#[cfg(test)]\nmod tests;\n"
                    '#[cfg(feature = "dev-capture")]\nmod lab;\n'
                    "// codex in a comment\n"
                    '#[cfg(all(test, unix))]\nfn helper() { let _ = "claude"; }\n'
                ),
                "src/features/tests.rs": 'const A: &str = "claude";\n',
                "src/features/lab.rs": 'const A: &str = "hermes";\n',
            }
        )
        self.assertEqual(found, [])

    def test_only_modules_reached_through_the_test_gate_are_exempt(self) -> None:
        names = 'const ID: &str = "codex";\n'
        found = self.scan(
            {
                "src/host/mod.rs": "#[cfg(test)]\nmod integration_tests;\nmod live;\n",
                "src/host/integration_tests/mod.rs": "mod local;\nmod remote;\n",
                "src/host/integration_tests/local.rs": names,
                "src/host/integration_tests/remote.rs": "mod harness;\n",
                "src/host/integration_tests/remote/harness.rs": names,
                "src/host/integration_tests/undeclared.rs": names,
                "src/host/live.rs": names,
            }
        )
        self.assertEqual(found, [
            "src/host/integration_tests/undeclared.rs:1: codex",
            "src/host/live.rs:1: codex",
        ])

    def test_a_listed_non_product_word_is_not_reported(self) -> None:
        self.assertEqual(
            self.scan({"src/cloud_access/history/mod.rs": 'pub const PAGE: &str = "cursor";\n'}),
            [],
        )

    def test_the_self_test_passes(self) -> None:
        MOD.self_test()


if __name__ == "__main__":
    unittest.main()
