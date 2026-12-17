"""Unit tests for tools/check-core-dependencies.py."""
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

TOOLS_DIR = Path(__file__).resolve().parents[3] / "tools"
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
                "core/client/Cargo.toml": crate(
                    "po-client",
                    '[dependencies]\npo-contracts = { path = "../contracts" }\n'
                    'russh = { path = "../../vendor/russh" }\n'
                    'reqwest = { package = "zed-reqwest", version = "0.12" }\n',
                ),
                "mobile/bridge/Cargo.toml": crate(
                    "po-mobile", '[dependencies]\npo-client = { path = "../../core/client" }\n'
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
                "core/client/Cargo.toml": crate(
                    "po-client", '[dev-dependencies]\npo-mobile = { path = "../../mobile/bridge" }\n'
                ),
                "mobile/bridge/Cargo.toml": crate("po-mobile"),
            }
        )
        self.assertEqual(
            found,
            ["core/client/Cargo.toml [dev-dependencies] po-mobile: path ../../mobile/bridge leaves core/vendor"],
        )


    def test_the_host_program_composes_core_but_never_the_desktop_gpui_or_the_client(self) -> None:
        found = self.scan(
            {
                "core/client/Cargo.toml": crate("po-client"),
                "core/providers/Cargo.toml": crate("po-providers"),
                "host/app/Cargo.toml": crate(
                    "puppyone-host",
                    '[dependencies]\npo-providers = { path = "../../core/providers" }\n'
                    'po-client = { path = "../../core/client" }\n'
                    'po-ui = { path = "../../desktop/ui" }\n'
                    'gpui = "0.2"\n'
                    '[dev-dependencies]\npo-client = { path = "../../core/client" }\n',
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "host/app/Cargo.toml [dependencies] po-client: the Host program may not depend on the client"
                " (only its tests may)",
                "host/app/Cargo.toml [dependencies] po-ui: path ../../desktop/ui leaves core/host/vendor",
                "host/app/Cargo.toml [dependencies] po-ui: desktop crate po-ui",
                "host/app/Cargo.toml [dependencies] gpui: GPUI crate gpui",
            ],
        )

    def test_the_client_reaches_the_engine_only_through_the_host_protocol(self) -> None:
        """The client speaks the Host protocol: it may not link the engine or the
        products (its tests may, to stand a Host up)."""
        found = self.scan(
            {
                "core/agent/Cargo.toml": crate("po-agent"),
                "core/providers/Cargo.toml": crate("po-providers"),
                "core/client/Cargo.toml": crate(
                    "po-client",
                    '[dependencies]\npo-agent = { path = "../agent" }\n'
                    'providers = { package = "po-providers", path = "../providers" }\n'
                    '[dev-dependencies]\npo-providers = { path = "../providers" }\n',
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "core/client/Cargo.toml [dependencies] po-agent: the client may not link the Agent engine"
                " (only its tests may)",
                "core/client/Cargo.toml [dependencies] providers: the client may not link the Agent engine"
                " (only its tests may)",
            ],
        )

    def test_test_tooling_may_bring_the_engine_into_the_client_as_an_optional_dependency(self) -> None:
        """`test-support` / `dev-capture` builds expose fixtures that stand an engine
        up; any other feature that turns the engine on links it into the client."""
        found = self.scan(
            {
                "core/agent/Cargo.toml": crate("po-agent"),
                "core/providers/Cargo.toml": crate("po-providers"),
                "core/client/Cargo.toml": crate(
                    "po-client",
                    '[dependencies]\npo-agent = { path = "../agent", optional = true }\n'
                    'po-providers = { path = "../providers", optional = true }\n'
                    '[features]\ntest-support = ["dep:po-agent", "po-providers/test-support"]\n'
                    'dev-capture = ["po-agent/dev-capture"]\n'
                    'engine = ["dep:po-providers"]\n',
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "core/client/Cargo.toml [dependencies] po-providers: the client may not link the Agent engine"
                " (only its tests may; feature engine turns it on)",
            ],
        )

    def test_core_may_not_reach_up_into_the_host_program(self) -> None:
        found = self.scan(
            {
                "core/client/Cargo.toml": crate(
                    "po-client", '[dev-dependencies]\nhost = { package = "puppyone-host", path = "../../host/app" }\n'
                ),
                "host/app/Cargo.toml": crate("puppyone-host"),
            }
        )
        self.assertEqual(
            found,
            ["core/client/Cargo.toml [dev-dependencies] host: path ../../host/app leaves core/vendor"],
        )


class EngineHasNoProductsTests(unittest.TestCase):
    def check(self, files: dict[str, str]) -> list[str]:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel, text in files.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            return MOD.engine_product_problems(root)

    def test_products_live_in_the_providers_crate_on_top_of_the_engine(self) -> None:
        found = self.check(
            {
                "core/agent/Cargo.toml": crate("po-agent", '[dependencies]\npo-contracts = { path = "../contracts" }\n'),
                "core/agent/src/agent/host/mod.rs": "use crate::agent::runtime::provider_bundle::ProviderBundle;\n",
                "core/providers/Cargo.toml": crate("po-providers", '[dependencies]\npo-agent = { path = "../agent" }\n'),
                "core/providers/src/agent/runtimes/codex/mod.rs": "pub mod bundle;\n",
            }
        )
        self.assertEqual(found, [])

    def test_the_engine_may_not_depend_on_or_hold_or_name_a_product_module(self) -> None:
        found = self.check(
            {
                "core/agent/Cargo.toml": crate(
                    "po-agent",
                    '[dependencies]\npo-providers = { path = "../providers" }\n'
                    '[dev-dependencies]\nproducts = { package = "po-providers", path = "../providers" }\n',
                ),
                "core/agent/src/agent/runtimes/codex/mod.rs": "pub mod bundle;\n",
                "core/agent/src/agent/host/agent_host.rs": (
                    "// crate::agent::runtimes in a comment is fine\n"
                    "use crate::agent::runtimes::codex::bundle;\n"
                ),
                "core/providers/Cargo.toml": crate("po-providers", '[dependencies]\npo-agent = { path = "../agent" }\n'),
            }
        )
        self.assertEqual(
            found,
            [
                "core/agent/Cargo.toml [dependencies] po-providers: the Agent engine may not depend on the products",
                "core/agent/Cargo.toml [dev-dependencies] products: the Agent engine may not depend on the products",
                "core/agent/src/agent/host/agent_host.rs:2: names a product module (crate::agent::runtimes)",
                "core/agent/src/agent/runtimes: product code inside the Agent engine (move it to core/providers)",
            ],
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
                "core/client/src/lib.rs": "pub(crate) use po_agent::agent;\n",
                "core/client/src/chat.rs": "use crate::agent::contract::protocol::AgentRequest;\n"
                "use crate::agent::agent_error::AgentError;\n",
            }
        )
        self.assertEqual(found, [])

    def test_a_new_engine_reference_fails(self) -> None:
        found = self.check(
            {
                "core/client/src/chat.rs": (
                    "use crate::agent::application::agent_service::AgentService;\n"
                    "use crate::agent::{host, contract};\n"
                    "fn f() { po_agent::agent::host::start(); }\n"
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "core/client/src/chat.rs: 3 Agent engine reference(s), baseline 0"
                " (reach the Agent host through the Host protocol)"
            ],
        )

    def test_baselined_references_may_only_shrink(self) -> None:
        files = {
            "core/client/src/old.rs": "use crate::agent::host::AgentHostHandle;\nuse crate::agent::host::X;\n",
            "core/client/src/other.rs": "use crate::agent::storage::Store;\n",
        }
        self.assertEqual(
            self.check(files, {"core/client/src/old.rs": 3, "core/client/src/other.rs": 1}), []
        )
        self.assertEqual(
            self.check(files, {"core/client/src/old.rs": 1, "core/client/src/other.rs": 1}),
            [
                "core/client/src/old.rs: 2 Agent engine reference(s), baseline 1"
                " (reach the Agent host through the Host protocol)"
            ],
        )


class RetiredNameGuardTests(unittest.TestCase):
    def check(self, files: dict[str, str]) -> list[str]:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel, text in files.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            return MOD.retired_name_problems(root)

    def test_retired_byo_names_fail_outside_target(self) -> None:
        found = self.check(
            {
                "core/client/src/bad.rs": (
                    "use crate::features::session_ports::cloud_byo::ByoSessionSummary;\n"
                    "fn x(_: CliAgentId) {}\n"
                ),
                "core/workspace/src/bad.rs": "pub trait RemoteByoDriver {}\n",
                "target/debug/ignored.rs": "cloud_byo remote_byo RemoteByoDriver\n",
                "core/client/src/good.rs": "pub struct CloudComputerSessionPort;\n",
            }
        )
        self.assertEqual(
            found,
            [
                "core/client/src/bad.rs:1: retired name cloud_byo",
                "core/client/src/bad.rs:2: retired name CliAgentId",
                "core/client/src/bad.rs:1: retired name ByoSessionSummary",
                "core/workspace/src/bad.rs:1: retired name RemoteByoDriver",
            ],
        )

    def test_retired_cloud_hosted_names_fail(self) -> None:
        found = self.check(
            {
                "core/client/src/bad.rs": (
                    "use crate::features::session_ports::cloud_hosted::CloudHostedSessionPort;\n"
                    "struct X(HubPool, HostedHistory, CloudAgentSessionPort);\n"
                ),
                "desktop/app/src/bad.rs": "pub struct HostedChats;\n",
                "core/client/src/good.rs": "pub struct CloudComputerSessionPort;\n",
            }
        )
        self.assertEqual(
            found,
            [
                "core/client/src/bad.rs:1: retired name cloud_hosted",
                "core/client/src/bad.rs:1: retired name CloudHostedSessionPort",
                "core/client/src/bad.rs:2: retired name CloudAgentSessionPort",
                "core/client/src/bad.rs:2: retired name HostedHistory",
                "core/client/src/bad.rs:2: retired name HubPool",
                "desktop/app/src/bad.rs:1: retired name HostedChats",
            ],
        )


class Step19EngineBoundaryGuardTests(unittest.TestCase):
    def write(self, files: dict[str, str]) -> tempfile.TemporaryDirectory:
        tmp = tempfile.TemporaryDirectory()
        root = Path(tmp.name)
        for rel, text in files.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        return tmp

    def test_mobile_and_client_may_not_reach_engine_directly_or_transitively(self) -> None:
        with self.write(
            {
                "Cargo.toml": ROOT_MANIFEST,
                "core/agent/Cargo.toml": crate("po-agent"),
                "core/providers/Cargo.toml": crate(
                    "po-providers", '[dependencies]\npo-agent = { path = "../agent" }\n'
                ),
                "core/helper/Cargo.toml": crate(
                    "po-helper", '[dependencies]\npo-agent = { path = "../agent" }\n'
                ),
                "core/client/Cargo.toml": crate(
                    "po-client", '[dependencies]\npo-helper = { path = "../helper" }\n'
                ),
                "mobile/bridge/Cargo.toml": crate(
                    "po-mobile",
                    '[dependencies]\npo-providers = { path = "../../core/providers" }\n',
                ),
            }
        ) as tmp:
            root = Path(tmp)
            direct = MOD.scan(root)
            self.assertTrue(any("po-mobile" in p or "mobile/bridge/Cargo.toml" in p for p in direct), direct)
            transitive = MOD.transitive_engine_dependency_problems(root)
            self.assertEqual(
                transitive,
                [
                    "po-client: reaches Agent engine transitively (po-client -> po-helper -> po-agent); "
                    "clients and mobile must not link po-agent/po-providers",
                    "po-mobile: reaches Agent engine transitively (po-mobile -> po-providers); "
                    "clients and mobile must not link po-agent/po-providers",
                ],
            )

    def test_desktop_ui_boundary_forbids_engine_internals_outside_bootstrap(self) -> None:
        with self.write(
            {
                "desktop/app/src/main.rs": "fn main() { po_providers::install(); }\n",
                "desktop/app/src/features/hosts/host_engine.rs": "fn f() { let _ = puppyone_host::run; }\n",
                "desktop/app/src/features/hosts/bootstrap.rs": "use po_providers::install;\n",
                "desktop/app/src/app/good.rs": "use crate::agent::contract::dto::SessionMetadata;\n",
                "desktop/app/src/app/bad.rs": (
                    "use crate::agent::connections::legacy_runtime_registry::Runtime;\n"
                    "use crate::agent::host::InstallationHost;\n"
                    "use crate::agent::model_connections::ModelConnectionService;\n"
                    "fn f() { po_providers::install(); }\n"
                ),
            }
        ) as tmp:
            found = MOD.desktop_ui_boundary_problems(Path(tmp))
            self.assertEqual(
                found,
                [
                    "desktop/app/src/app/bad.rs:1: forbidden desktop UI engine reference `crate::agent::connections` (use po-client / po-contracts instead)",
                    "desktop/app/src/app/bad.rs:2: forbidden desktop UI engine reference `crate::agent::host` (use po-client / po-contracts instead)",
                    "desktop/app/src/app/bad.rs:3: forbidden desktop UI engine reference `crate::agent::model_connections` (use po-client / po-contracts instead)",
                    "desktop/app/src/app/bad.rs:4: forbidden desktop UI engine reference `po_providers::install()` (use po-client / po-contracts instead)",
                ],
            )


if __name__ == "__main__":
    unittest.main()
