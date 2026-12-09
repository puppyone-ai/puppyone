"""Unit tests for tools/check-core-dependencies.py."""
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

TOOLS_DIR = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location(
    "check_core_dependencies", TOOLS_DIR / "check-core-dependencies.py"
)
MOD = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MOD)

ROOT_MANIFEST = """
[workspace]
members = ["core/*", "desktop/*", "mobile/bridge"]

[workspace.dependencies]
po-ui = { path = "desktop/ui" }
serde = "1"
"""


def crate(name: str, deps: str = "") -> str:
    return f'[package]\nname = "{name}"\nversion = "0.1.0"\n\n{deps}'


class CheckCoreDependenciesTests(unittest.TestCase):
    def scan(self, files: dict[str, str]) -> list[str]:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            layout = {
                "Cargo.toml": ROOT_MANIFEST,
                "desktop/ui/Cargo.toml": crate("po-ui", '[dependencies]\ngpui = "0.2"\n'),
                "desktop/app/Cargo.toml": crate("po-app"),
                "vendor/gpui-base/Cargo.toml": crate("gpui-base"),
                "vendor/russh/Cargo.toml": crate("russh"),
                **files,
            }
            for rel, text in layout.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            return MOD.scan(root)

    def test_core_on_core_vendor_and_third_party_crates_passes(self) -> None:
        found = self.scan(
            {
                "core/contracts/Cargo.toml": crate("po-contracts", '[dependencies]\nserde = { workspace = true }\n'),
                "core/session/Cargo.toml": crate(
                    "po-session",
                    '[dependencies]\npo-contracts = { path = "../contracts" }\n'
                    'russh = { path = "../../vendor/russh" }\n'
                    'reqwest = { package = "zed-reqwest", version = "0.12" }\n',
                ),
                "mobile/bridge/Cargo.toml": crate(
                    "po-mobile", '[dependencies]\npo-session = { path = "../../core/session" }\n'
                ),
            }
        )
        self.assertEqual(found, [])

    def test_gpui_is_refused_under_any_key_rename_or_target(self) -> None:
        found = self.scan(
            {
                "core/workspace/Cargo.toml": crate(
                    "po-workspace",
                    '[dependencies]\ngpui = "0.2"\nui = { package = "gpui-component", version = "0.8" }\n'
                    '[target.\'cfg(target_os = "macos")\'.dev-dependencies]\n'
                    'base = { path = "../../vendor/gpui-base" }\n',
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "core/workspace/Cargo.toml [dependencies] gpui: GPUI crate gpui",
                "core/workspace/Cargo.toml [dependencies] ui: GPUI crate gpui-component",
                "core/workspace/Cargo.toml [target.cfg(target_os = \"macos\").dev-dependencies] base: "
                "GPUI crate gpui-base",
            ],
        )

    def test_desktop_crates_are_refused_by_path_or_workspace_inheritance(self) -> None:
        found = self.scan(
            {
                "core/agent/Cargo.toml": crate(
                    "po-agent", '[dependencies]\napp = { path = "../../desktop/app" }\n'
                ),
                "mobile/bridge/Cargo.toml": crate("po-mobile", "[dependencies]\npo-ui = { workspace = true }\n"),
            }
        )
        self.assertEqual(
            found,
            [
                "core/agent/Cargo.toml [dependencies] app: path ../../desktop/app leaves core/vendor",
                "core/agent/Cargo.toml [dependencies] app: desktop crate po-app",
                "mobile/bridge/Cargo.toml [dependencies] po-ui: path desktop/ui leaves core/mobile/vendor",
                "mobile/bridge/Cargo.toml [dependencies] po-ui: desktop crate po-ui",
            ],
        )

    def test_core_may_not_reach_up_into_mobile(self) -> None:
        found = self.scan(
            {
                "core/session/Cargo.toml": crate(
                    "po-session", '[dev-dependencies]\npo-mobile = { path = "../../mobile/bridge" }\n'
                ),
                "mobile/bridge/Cargo.toml": crate("po-mobile"),
            }
        )
        self.assertEqual(
            found,
            ["core/session/Cargo.toml [dev-dependencies] po-mobile: path ../../mobile/bridge leaves core/vendor"],
        )


class ClientEngineReferenceTests(unittest.TestCase):
    def check(self, files: dict[str, str], baseline: dict[str, int] | None = None) -> list[str]:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel, text in files.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            if baseline is not None:
                (root / "tools").mkdir(exist_ok=True)
                (root / "tools/client-engine-baseline.json").write_text(json.dumps(baseline))
            return MOD.engine_problems(root)

    def test_contract_references_and_the_root_alias_are_not_engine_references(self) -> None:
        found = self.check(
            {
                "core/session/src/lib.rs": "pub(crate) use po_agent::agent;\n",
                "core/session/src/chat.rs": "use crate::agent::contract::protocol::AgentRequest;\n",
            }
        )
        self.assertEqual(found, [])

    def test_a_new_engine_reference_fails(self) -> None:
        found = self.check(
            {
                "core/session/src/chat.rs": (
                    "use crate::agent::application::agent_service::AgentService;\n"
                    "use crate::agent::{host, contract};\n"
                    "fn f() { po_agent::agent::host::start(); }\n"
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "core/session/src/chat.rs: 3 Agent engine reference(s), baseline 0"
                " (reach the Agent host through the Host protocol)"
            ],
        )

    def test_baselined_references_may_only_shrink(self) -> None:
        files = {
            "core/session/src/old.rs": "use crate::agent::host::AgentHostHandle;\nuse crate::agent::host::X;\n",
            "core/client/src/renamed.rs": "use crate::agent::storage::Store;\n",
        }
        self.assertEqual(
            self.check(files, {"core/session/src/old.rs": 3, "core/client/src/renamed.rs": 1}), []
        )
        self.assertEqual(
            self.check(files, {"core/session/src/old.rs": 1, "core/client/src/renamed.rs": 1}),
            [
                "core/session/src/old.rs: 2 Agent engine reference(s), baseline 1"
                " (reach the Agent host through the Host protocol)"
            ],
        )


if __name__ == "__main__":
    unittest.main()
