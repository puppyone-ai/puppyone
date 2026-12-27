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
members = ["client", "agent/*", "shared/rust/*", "server/*", "desktop/*", "mobile/bridge"]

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

    def test_application_coordinates_cloud_and_server_access(self):
        found = self.scan({
            "client/src/application/screen/session.rs":
                "use crate::{cloud_access::gateway, server_access::screen};",
            "client/src/cloud_access/gateway/mod.rs":
                "use crate::application::screen::ScreenFailure;",
            "client/src/server_access/screen/mod.rs":
                'use po_transport::auth::ServerTunnel; // crate::cloud_access::gateway\n'
                'const ROUTE: &str = "crate::cloud_access::request";',
        })
        self.assertEqual(found, [])

    def test_adapters_can_use_contracts_but_not_coordinate_application_workflows(self):
        paths = {
            "client/src/server_access/connections.rs":
                "fn new() { crate::application::computers::directory::read_inventory(self); }",
            "client/src/cloud_access/projects/list.rs":
                "use crate::application::{computers::directory as alias, screen::ScreenFailure};",
            "client/src/server_access/agent/lookup.rs":
                "use super::super::super::application::account::home_details::*;",
            "client/src/server_access/screen/mod.rs":
                "use crate::application::{screen::DisplayInfo, computers::Device};",
            "client/src/cloud_access/workbench/mod.rs":
                "use crate::application::workspace::{contracts::*, ports::*, Workspace};",
        }
        found = self.scan(paths)
        self.assertEqual(len(found), 3, found)
        self.assertTrue(all("imports Application workflow" in issue for issue in found))

    def test_moved_operations_cannot_reopen_the_public_access_api(self):
        found = self.scan({
            "client/src/cloud_access/catalog/native.rs":
                "pub fn read_projects() {} pub(crate) fn last_activity() {}",
            "client/src/cloud_access/projects/mod.rs":
                "pub async fn create_project_with_appearance() {}",
            "client/src/cloud_access/projects/publication/git.rs":
                "pub fn detach() {} // pub fn reviewed_remotes() {}",
            "client/src/cloud_access/computers/mod.rs":
                'const SAMPLE: &str = "pub fn server_chat_page()";',
            "client/src/application/computers/creation.rs":
                "pub fn create_project() {}",
        })
        self.assertEqual(len(found), 3, found)
        self.assertTrue(all("must stay crate-private" in issue for issue in found))

    def test_native_settings_history_and_membership_writes_require_application(self):
        found = self.scan({
            "client/src/cloud_access/organizations/mod.rs":
                "pub fn transfer_ownership() {} pub(crate) fn members() {}",
            "client/src/cloud_access/computers/sandbox.rs":
                "pub fn update_project_sandbox() {}",
            "client/src/cloud_access/history/native.rs": "pub async fn read_page() {}",
            "client/src/cloud_access/devices/clients.rs": "pub fn revoke() {}",
            "client/src/cloud_access/presence.rs": "pub fn heartbeat() {}",
            "client/src/cloud_access/workbench/opening.rs": "pub fn prepare() {}",
            "client/src/application/account/spaces.rs": "pub fn members() {}",
            "client/src/cloud_access/billing/mod.rs": "pub fn checkout() {}",
            "client/src/server_access/agent/channel/client.rs": "pub fn sync_local_directory() {}",
        })
        self.assertEqual(len(found), 8, found)
        self.assertTrue(all("must stay crate-private" in issue for issue in found))

    def test_neither_access_module_can_import_its_sibling(self):
        found = self.scan({
            "client/src/server_access/screen/mod.rs":
                "use crate::{application::screen, cloud_access::{gateway as relay}};",
            "client/src/cloud_access/gateway/mod.rs":
                "use super::super::server_access::connections;",
            "client/src/cloud_access/gateway/screen.rs":
                "fn open() { crate::server_access::screen::client(); }",
        })
        self.assertEqual(len(found), 3, found)
        self.assertTrue(any("server_access imports crate::cloud_access" in e for e in found))
        self.assertTrue(any("cloud_access imports crate::server_access" in e for e in found))

    def test_core_on_core_vendor_and_third_party_crates_passes(self) -> None:
        found = self.scan(
            {
                "shared/rust/contracts/Cargo.toml": crate("po-contracts", '[dependencies]\nserde = { workspace = true }\n'),
                "client/Cargo.toml": crate(
                    "po-client",
                    '[dependencies]\npo-contracts = { path = "../shared/rust/contracts" }\n'
                    'russh = { path = "../vendor/russh" }\n'
                    'reqwest = { package = "zed-reqwest", version = "0.12" }\n',
                ),
                "mobile/bridge/Cargo.toml": crate(
                    "po-mobile", '[dependencies]\npo-client = { path = "../../client" }\n'
                ),
            }
        )
        self.assertEqual(found, [])

    def test_native_clients_cannot_reintroduce_a_direct_transport(self):
        found = self.scan({
            "Cargo.toml": ROOT_MANIFEST + 'net = { package = "reqwest", version = "0.12" }\n',
            "desktop/app/Cargo.toml": crate("po-app",
                '[dependencies]\nnet = { workspace = true }\n'
                '[dev-dependencies]\nwebrtc = "0.17"\n'),
            "mobile/bridge/Cargo.toml": crate("po-mobile",
                '[target.\'cfg(unix)\'.dependencies]\n'
                'connection = { package = "po-transport", path = "../../shared/rust/transport" }\n'),
        })
        self.assertEqual(found, [
            "desktop/app/Cargo.toml [dependencies] net: move reqwest transport into po-client",
            "mobile/bridge/Cargo.toml [target.cfg(unix).dependencies] connection: move po-transport transport into po-client",
        ])

    def test_gpui_is_refused_under_any_key_rename_or_target(self) -> None:
        found = self.scan(
            {
                "client/Cargo.toml": crate(
                    "po-client",
                    '[dependencies]\ngpui = "0.2"\nui = { package = "gpui-component", version = "0.8" }\n'
                    '[target.\'cfg(target_os = "macos")\'.dev-dependencies]\n'
                    'base = { path = "../vendor/gpui-base" }\n',
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "client/Cargo.toml [dependencies] gpui: GPUI crate gpui",
                "client/Cargo.toml [dependencies] ui: GPUI crate gpui-component",
                "client/Cargo.toml [target.cfg(target_os = \"macos\").dev-dependencies] base: "
                "GPUI crate gpui-base",
            ],
        )

    def test_desktop_crates_are_refused_by_path_or_workspace_inheritance(self) -> None:
        found = self.scan(
            {
                "agent/engine/Cargo.toml": crate(
                    "po-agent", '[dependencies]\napp = { path = "../../desktop/app" }\n'
                ),
                "mobile/bridge/Cargo.toml": crate("po-mobile", "[dependencies]\npo-ui = { workspace = true }\n"),
            }
        )
        self.assertEqual(
            found,
            [
                "agent/engine/Cargo.toml [dependencies] app: path ../../desktop/app leaves shared/agent/vendor",
                "agent/engine/Cargo.toml [dependencies] app: desktop crate po-app",
                "mobile/bridge/Cargo.toml [dependencies] po-ui: path desktop/ui leaves shared/client/agent/mobile/vendor",
                "mobile/bridge/Cargo.toml [dependencies] po-ui: desktop crate po-ui",
            ],
        )

    def test_core_may_not_reach_up_into_mobile(self) -> None:
        found = self.scan(
            {
                "client/Cargo.toml": crate(
                    "po-client", '[dev-dependencies]\npo-mobile = { path = "../mobile/bridge" }\n'
                ),
                "mobile/bridge/Cargo.toml": crate("po-mobile"),
            }
        )
        self.assertEqual(
            found,
            ["client/Cargo.toml [dev-dependencies] po-mobile: path ../mobile/bridge leaves shared/client/agent/vendor"],
        )


    def test_the_host_program_composes_core_but_never_the_desktop_gpui_or_the_client(self) -> None:
        found = self.scan(
            {
                "client/Cargo.toml": crate("po-client"),
                "agent/providers/Cargo.toml": crate("po-providers"),
                "server/app/Cargo.toml": crate(
                    "puppyone-server",
                    '[dependencies]\npo-providers = { path = "../../agent/providers" }\n'
                    'po-client = { path = "../../client" }\n'
                    'po-ui = { path = "../../desktop/ui" }\n'
                    'gpui = "0.2"\n'
                    '[dev-dependencies]\npo-client = { path = "../../client" }\n',
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "server/app/Cargo.toml [dependencies] po-client: the Server application may not depend on the client"
                " (only its tests may)",
                "server/app/Cargo.toml [dependencies] po-ui: path ../../desktop/ui leaves shared/agent/server/vendor",
                "server/app/Cargo.toml [dependencies] po-ui: desktop crate po-ui",
                "server/app/Cargo.toml [dependencies] gpui: GPUI crate gpui",
            ],
        )

    def test_the_client_reaches_the_engine_only_through_the_host_protocol(self) -> None:
        """The client speaks the Server protocol: it may not link the engine or the
        products (its tests may, to start a Server)."""
        found = self.scan(
            {
                "agent/engine/Cargo.toml": crate("po-agent"),
                "agent/providers/Cargo.toml": crate("po-providers"),
                "client/Cargo.toml": crate(
                    "po-client",
                    '[dependencies]\npo-agent = { path = "../agent/engine" }\n'
                    'providers = { package = "po-providers", path = "../agent/providers" }\n'
                    '[dev-dependencies]\npo-providers = { path = "../agent/providers" }\n',
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "client/Cargo.toml [dependencies] po-agent: the client may not link the Agent engine"
                " (only its tests may)",
                "client/Cargo.toml [dependencies] providers: the client may not link the Agent engine"
                " (only its tests may)",
            ],
        )

    def test_test_tooling_may_bring_the_engine_into_the_client_as_an_optional_dependency(self) -> None:
        """`test-support` / `dev-capture` builds expose fixtures that stand an engine
        up; any other feature that turns the engine on links it into the client."""
        found = self.scan(
            {
                "agent/engine/Cargo.toml": crate("po-agent"),
                "agent/providers/Cargo.toml": crate("po-providers"),
                "client/Cargo.toml": crate(
                    "po-client",
                    '[dependencies]\npo-agent = { path = "../agent/engine", optional = true }\n'
                    'po-providers = { path = "../agent/providers", optional = true }\n'
                    '[features]\ntest-support = ["dep:po-agent", "po-providers/test-support"]\n'
                    'dev-capture = ["po-agent/dev-capture"]\n'
                    'engine = ["dep:po-providers"]\n',
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "client/Cargo.toml [dependencies] po-providers: the client may not link the Agent engine"
                " (only its tests may; feature engine turns it on)",
            ],
        )

    def test_core_may_not_reach_up_into_the_host_program(self) -> None:
        found = self.scan(
            {
                "client/Cargo.toml": crate(
                    "po-client", '[dev-dependencies]\nhost = { package = "puppyone-server", path = "../server/app" }\n'
                ),
                "server/app/Cargo.toml": crate("puppyone-server"),
            }
        )
        self.assertEqual(
            found,
            ["client/Cargo.toml [dev-dependencies] host: path ../server/app leaves shared/client/agent/vendor"],
        )


    def test_server_channels_cannot_boot_another_agent_engine(self) -> None:
        self.assertEqual(
            self.scan({
                "server/modules/agent-runtime/src/runtime/serve.rs": "start_production_engine(config);",
                "server/modules/agent-runtime/src/runtime/agent_executor.rs":
                    "// start_production_engine belongs to the Server\n"
                    "use po_providers::{start_production_engine as boot};",
                "desktop/app/src/features/session_ports/test_engine.rs": "start_production_engine(config);",
                "desktop/app/src/features/computers/bootstrap.rs": "po_providers::start_production_engine(config);",
            }),
            [
                "server/modules/agent-runtime/src/runtime/agent_executor.rs:2: use the Server's existing Agent engine",
                "desktop/app/src/features/computers/bootstrap.rs:1: use the Server's existing Agent engine",
            ],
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
                "agent/engine/Cargo.toml": crate("po-agent", '[dependencies]\npo-contracts = { path = "../shared/rust/contracts" }\n'),
                "agent/engine/src/agent/bootstrap/mod.rs": "use crate::agent::runtime::provider_bundle::ProviderBundle;\n",
                "agent/providers/Cargo.toml": crate("po-providers", '[dependencies]\npo-agent = { path = "../agent/engine" }\n'),
                "agent/providers/src/agent/runtimes/codex/mod.rs": "pub mod bundle;\n",
            }
        )
        self.assertEqual(found, [])

    def test_the_engine_may_not_depend_on_or_hold_or_name_a_product_module(self) -> None:
        found = self.check(
            {
                "agent/engine/Cargo.toml": crate(
                    "po-agent",
                    '[dependencies]\npo-providers = { path = "../agent/providers" }\n'
                    '[dev-dependencies]\nproducts = { package = "po-providers", path = "../agent/providers" }\n',
                ),
                "agent/engine/src/agent/runtimes/codex/mod.rs": "pub mod bundle;\n",
                "agent/engine/src/agent/bootstrap/engine.rs": (
                    "// crate::agent::runtimes in a comment is fine\n"
                    "use crate::agent::runtimes::codex::bundle;\n"
                ),
                "agent/providers/Cargo.toml": crate("po-providers", '[dependencies]\npo-agent = { path = "../agent/engine" }\n'),
            }
        )
        self.assertEqual(
            found,
            [
                "agent/engine/Cargo.toml [dependencies] po-providers: the Agent engine may not depend on the products",
                "agent/engine/Cargo.toml [dev-dependencies] products: the Agent engine may not depend on the products",
                "agent/engine/src/agent/bootstrap/engine.rs:2: names a product module (crate::agent::runtimes)",
                "agent/engine/src/agent/runtimes: product code inside the Agent engine (move it to agent/providers)",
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
                "client/src/lib.rs": "pub(crate) use po_agent::agent;\n",
                "client/src/chat.rs": "use crate::agent::contract::protocol::AgentRequest;\n"
                "use crate::agent::agent_error::AgentError;\n",
            }
        )
        self.assertEqual(found, [])

    def test_a_new_engine_reference_fails(self) -> None:
        found = self.check(
            {
                "client/src/chat.rs": (
                    "use crate::agent::application::agent_service::AgentService;\n"
                    "use crate::agent::{bootstrap, contract};\n"
                    "fn f() { po_agent::agent::bootstrap::start(); }\n"
                ),
            }
        )
        self.assertEqual(
            found,
            [
                "client/src/chat.rs: 3 Agent engine reference(s), baseline 0"
                " (reach the Agent engine through the Server protocol)"
            ],
        )

    def test_baselined_references_may_only_shrink(self) -> None:
        files = {
            "client/src/old.rs": "use crate::agent::bootstrap::AgentEngineHandle;\nuse crate::agent::bootstrap::X;\n",
            "client/src/other.rs": "use crate::agent::storage::Store;\n",
        }
        self.assertEqual(
            self.check(files, {"client/src/old.rs": 3, "client/src/other.rs": 1}), []
        )
        self.assertEqual(
            self.check(files, {"client/src/old.rs": 1, "client/src/other.rs": 1}),
            [
                "client/src/old.rs: 2 Agent engine reference(s), baseline 1"
                " (reach the Agent engine through the Server protocol)"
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
                "client/src/bad.rs": (
                    "use crate::features::session_ports::cloud_byo::ByoSessionSummary;\n"
                    "fn x(_: CliAgentId) {}\n"
                ),
                "client/src/cloud_access/bad.rs": "pub trait RemoteByoDriver {}\n",
                "target/debug/ignored.rs": "cloud_byo remote_byo RemoteByoDriver\n",
                "client/src/good.rs": "pub struct CloudComputerSessionPort;\n",
            }
        )
        self.assertEqual(
            found,
            [
                "client/src/bad.rs:1: retired name cloud_byo",
                "client/src/bad.rs:2: retired name CliAgentId",
                "client/src/bad.rs:1: retired name ByoSessionSummary",
                "client/src/cloud_access/bad.rs:1: retired name RemoteByoDriver",
            ],
        )

    def test_retired_cloud_hosted_names_fail(self) -> None:
        found = self.check(
            {
                "client/src/bad.rs": (
                    "use crate::features::session_ports::cloud_hosted::CloudHostedSessionPort;\n"
                    "struct X(HubPool, HostedHistory, CloudAgentSessionPort);\n"
                ),
                "desktop/app/src/bad.rs": "pub struct HostedChats;\n",
                "client/src/good.rs": "pub struct CloudComputerSessionPort;\n",
            }
        )
        self.assertEqual(
            found,
            [
                "client/src/bad.rs:1: retired name cloud_hosted",
                "client/src/bad.rs:1: retired name CloudHostedSessionPort",
                "client/src/bad.rs:2: retired name CloudAgentSessionPort",
                "client/src/bad.rs:2: retired name HostedHistory",
                "client/src/bad.rs:2: retired name HubPool",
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
                "agent/engine/Cargo.toml": crate("po-agent"),
                "agent/providers/Cargo.toml": crate(
                    "po-providers", '[dependencies]\npo-agent = { path = "../agent/engine" }\n'
                ),
                "shared/rust/helper/Cargo.toml": crate(
                    "po-helper", '[dependencies]\npo-agent = { path = "../agent/engine" }\n'
                ),
                "client/Cargo.toml": crate(
                    "po-client", '[dependencies]\npo-helper = { path = "../shared/rust/helper" }\n'
                ),
                "mobile/bridge/Cargo.toml": crate(
                    "po-mobile",
                    '[dependencies]\npo-providers = { path = "../../agent/providers" }\n',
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
                "desktop/app/src/features/computers/server_process.rs": "fn f() { let _ = puppyone_server::run; }\n",
                "desktop/app/src/features/computers/bootstrap.rs": "use po_providers::install;\n",
                "desktop/app/src/app/good.rs": "use crate::agent::contract::dto::SessionMetadata;\n",
                "desktop/app/src/app/bad.rs": (
                    "use crate::agent::connections::legacy_runtime_registry::Runtime;\n"
                    "use crate::agent::bootstrap::InstallationDiscovery;\n"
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
                    "desktop/app/src/app/bad.rs:2: forbidden desktop UI engine reference `crate::agent::bootstrap` (use po-client / po-contracts instead)",
                    "desktop/app/src/app/bad.rs:3: forbidden desktop UI engine reference `crate::agent::model_connections` (use po-client / po-contracts instead)",
                    "desktop/app/src/app/bad.rs:4: forbidden desktop UI engine reference `po_providers::install()` (use po-client / po-contracts instead)",
                ],
            )


if __name__ == "__main__":
    unittest.main()
