"""Unit tests for tools/check-cloud-api-contract.py (offline, deterministic)."""

from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path

TOOLS_DIR = Path(__file__).resolve().parents[3] / "tools"
REPO_ROOT = TOOLS_DIR.parent
SCRIPT_PATH = TOOLS_DIR / "check-cloud-api-contract.py"


def _load_module():
    spec = importlib.util.spec_from_file_location("check_cloud_api_contract", SCRIPT_PATH)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


CONTRACT = _load_module()


class CloudApiContractExtractorTests(unittest.TestCase):
    def test_host_registration_is_detected_without_any_client_call(self):
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / "service.rs"
            file.write_text('fn register(&self) { self.api("POST", "/hosts/devices", Some(body)) }')
            calls = CONTRACT.extract_from_rust_file(file, "service.rs")
            self.assertIn(("POST", "/api/v1/hosts/devices"), {(c.method, c.path) for c in calls})

    def test_test_fields_do_not_hide_the_next_impl(self):
        source = """
struct Client {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) mock: Option<(TempDir, Keys)>,
}
impl Client {
    #[cfg(test)]
    fn fake(&self) { self.api("GET", "/test-only", None); }
    fn register(&self) { self.api("POST", "/hosts/devices", Some(body)); }
}
"""
        stripped = CONTRACT.strip_cfg_test_items(source)
        self.assertIn("/hosts/devices", stripped)
        self.assertNotIn("/test-only", stripped)
        self.assertEqual(source.count("\n"), stripped.count("\n"))

    def test_device_ssh_is_a_websocket_tunnel(self):
        with tempfile.TemporaryDirectory() as directory:
            file = Path(directory) / "remote.rs"
            file.write_text('fn url() { format!("/api/v1/hosts/devices/{}/tunnel", id); '
                            'format!("/api/v1/hosts/devices/{canonical}/apps") }')
            calls = CONTRACT.extract_from_rust_file(file, "remote.rs")
            self.assertIn(("websocket", "/api/v1/hosts/devices/{param}/apps"),
                          {(c.transport, c.path) for c in calls})
            self.assertIn(("websocket", "/api/v1/hosts/devices/{param}/tunnel"),
                          {(c.transport, c.path) for c in calls})

    def _build_fixture_repo(self, root: Path) -> None:
        (root / "package.json").write_text(json.dumps({"version": "0.6.0"}), encoding="utf-8")
        sample = root / "client" / "src" / "sample_cloud.rs"
        sample.parent.mkdir(parents=True, exist_ok=True)
        sample.write_text(
            """
// Commented fake route must be ignored: "/projects/commented"
/* Block comment: Method::GET, "/projects/block-comment" */
struct Client;
impl Client {
    fn base(project: &str) -> Result<String, ()> {
        Ok(format!("/projects/{}/chat-apps", project))
    }
    fn path(org: &str, suffix: &str) -> Result<String, ()> {
        Ok(format!("/billing/organizations/{}/{suffix}", org))
    }
    fn get(&self, path: String) -> Result<(), ()> {
        self.send(Method::GET, path, None)
    }
    fn endpoint(&self, suffix: &str, method: Method) -> ApiRequest {
        ApiRequest {
            method,
            path: format!("/projects/{}/workbench{suffix}", self.project_id),
        }
    }
    pub fn list(&self, project: &str, org: &str, seats: bool) {
        let _ = self.send(Method::GET, Self::base(project).unwrap(), None);
        let sessions = format!("{}/sessions", Self::base(project).unwrap());
        let _ = self.send(Method::GET, sessions, None);
        let suffix = if seats { "seats/change" } else { "plan/change" };
        let _ = self.send(Method::POST, Self::path(org, suffix).unwrap(), None);
        let _ = self.get(format!("/projects/{}", project));
        let _ = self.endpoint("/files", None, Method::GET, None);
        let path = format!("/projects/{}/workbench/presence", project);
        let _ = ApiRequest { method: Method::POST, path };
        let _ = self.public("/ai/catalog");
        let _ = person
            .api("DELETE", &format!("/hosts/devices/{org}/folders/{project}"), None);
        let _ = self.client.get(format!("{}/hosts/ssh-authority", self.deployment));
        let url = env.api_url("/auth/config", &[]).unwrap();
        let _ = self.client(&url).get(url);
        let _ws = env.api_url(&format!("/projects/{project}/workbench/screen/stream"), &[]).unwrap();
    }
}

#[cfg(test)]
mod unit_tests {
    fn test_only_route() {
        let _ = ApiRequest {
            method: Method::DELETE,
            path: "/projects/test-only-must-not-appear".into(),
        };
    }
}
""",
            encoding="utf-8",
        )
        # Excluded test-only file (#![cfg(test)])
        test_only = root / "client" / "src" / "acceptance.rs"
        test_only.write_text(
            """#![cfg(test)]
fn ignored() {
    let _ = ApiRequest { method: Method::POST, path: "/projects/ignored".into() };
}
""",
            encoding="utf-8",
        )
        # Excluded dev mock directory
        dev_mock = root / "desktop" / "app" / "src" / "app" / "dev" / "lab.rs"
        dev_mock.parent.mkdir(parents=True, exist_ok=True)
        dev_mock.write_text(
            'fn mock() { let _ = ApiRequest { method: Method::GET, path: "/projects/dev-only".into() }; }',
            encoding="utf-8",
        )

    def test_extracts_all_production_patterns_and_excludes_tests_and_comments(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self._build_fixture_repo(root)
            manifest = CONTRACT.extract_usage_manifest(root)
            endpoints = {(e["method"], e["path"]) for e in manifest["endpoints"]}
            websockets = {w["path"] for w in manifest["websockets"]}

            expected_http = {
                ("GET", "/api/v1/projects/{param}/chat-apps"),
                ("GET", "/api/v1/projects/{param}/chat-apps/sessions"),
                ("POST", "/api/v1/billing/organizations/{param}/seats/change"),
                ("POST", "/api/v1/billing/organizations/{param}/plan/change"),
                ("GET", "/api/v1/projects/{param}"),
                ("GET", "/api/v1/projects/{param}/workbench/files"),
                ("POST", "/api/v1/projects/{param}/workbench/presence"),
                ("GET", "/api/v1/ai/catalog"),
                ("DELETE", "/api/v1/hosts/devices/{param}/folders/{param}"),
                ("GET", "/api/v1/hosts/ssh-authority"),
                ("GET", "/api/v1/auth/config"),
            }
            self.assertEqual(endpoints, expected_http)
            self.assertEqual(
                websockets,
                {"/api/v1/projects/{param}/workbench/screen/stream"},
            )

    def test_openapi_matching_handles_param_names_enums_and_detects_missing_routes(self):
        manifest = {
            "endpoints": [
                {"method": "GET", "path": "/api/v1/projects/{param}/workbench", "sources": ["a.rs:1"]},
                {"method": "GET", "path": "/api/v1/projects/{param}/access/sessions", "sources": ["a.rs:2"]},
                {"method": "POST", "path": "/api/v1/projects/{param}/missing", "sources": ["a.rs:3"]},
                {"method": "DELETE", "path": "/api/v1/projects/{param}/workbench", "sources": ["a.rs:4"]},
                {"method": "GET", "path": "/api/v1/projects/{param}/access/bogus", "sources": ["a.rs:5"]},
            ]
        }
        openapi = {
            "paths": {
                "/api/v1/projects/{project_id}/workbench": {
                    "get": {"responses": {"200": {}}},
                },
                "/api/v1/projects/{project_id}/access/{collection}": {
                    "get": {
                        "parameters": [
                            {"name": "project_id", "in": "path", "schema": {"type": "string"}},
                            {
                                "name": "collection",
                                "in": "path",
                                "schema": {
                                    "type": "string",
                                    "enum": ["invitations", "requests", "grants", "sessions"],
                                },
                            },
                        ],
                        "responses": {"200": {}},
                    }
                },
            }
        }
        result = CONTRACT.check_manifest_against_openapi(manifest, openapi)
        self.assertFalse(result.ok)
        matched = {(m["method"], m["path"]) for m in result.matched}
        missing = {(m["method"], m["path"]) for m in result.missing}
        self.assertEqual(
            matched,
            {
                ("GET", "/api/v1/projects/{param}/workbench"),
                ("GET", "/api/v1/projects/{param}/access/sessions"),
            },
        )
        self.assertEqual(
            missing,
            {
                ("POST", "/api/v1/projects/{param}/missing"),
                ("DELETE", "/api/v1/projects/{param}/workbench"),
                ("GET", "/api/v1/projects/{param}/access/bogus"),
            },
        )

    def test_cli_generate_check_manifest_and_openapi_exit_codes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self._build_fixture_repo(root)
            manifest_path = root / "contracts" / "cloud-api-usage.json"
            openapi_path = root / "openapi.json"

            # Generate manifest with release metadata
            rc = CONTRACT.main(
                [
                    "--repo-root",
                    str(root),
                    "--manifest",
                    str(manifest_path),
                    "--generate",
                    "--release-metadata",
                    "--commit",
                    "a" * 40,
                ]
            )
            self.assertEqual(rc, 0)
            written = json.loads(manifest_path.read_text(encoding="utf-8"))
            self.assertEqual(written["version"], "0.6.0")
            self.assertEqual(written["commit"], "a" * 40)

            # Check manifest passes when unchanged
            self.assertEqual(
                CONTRACT.main(["--repo-root", str(root), "--manifest", str(manifest_path), "--check-manifest"]),
                0,
            )

            # Build complete matching OpenAPI -> exits 0
            openapi_paths = {}
            for ep in written["endpoints"]:
                openapi_paths.setdefault(ep["path"], {})[ep["method"].lower()] = {}
            openapi_path.write_text(json.dumps({"paths": openapi_paths}), encoding="utf-8")
            self.assertEqual(
                CONTRACT.main(
                    [
                        "--repo-root",
                        str(root),
                        "--manifest",
                        str(manifest_path),
                        "--openapi",
                        str(openapi_path),
                    ]
                ),
                0,
            )

            # Remove one route from OpenAPI -> exits 1
            del openapi_paths["/api/v1/auth/config"]
            openapi_path.write_text(json.dumps({"paths": openapi_paths}), encoding="utf-8")
            self.assertEqual(
                CONTRACT.main(
                    [
                        "--repo-root",
                        str(root),
                        "--manifest",
                        str(manifest_path),
                        "--openapi",
                        str(openapi_path),
                    ]
                ),
                1,
            )

            # Tamper with manifest -> --check-manifest exits 1
            written["endpoints"].pop()
            manifest_path.write_text(json.dumps(written), encoding="utf-8")
            self.assertEqual(
                CONTRACT.main(["--repo-root", str(root), "--manifest", str(manifest_path), "--check-manifest"]),
                1,
            )

    def test_only_presence_client_with_a_fallback_is_optional(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            client = root / "client/src/cloud_access/presence.rs"
            client.parent.mkdir(parents=True)
            source = '''fn ping() {
                let path = format!("/projects/{}/workbench/presence", project);
                let _ = self.transport.request(ApiRequest { method: Method::POST, path, body: None });
            }'''
            client.write_text(source)
            manifest = CONTRACT.extract_usage_manifest(root)
            self.assertEqual(manifest["endpoints"], [])
            self.assertEqual(len(manifest["optional_endpoints"]), 1)
            client.with_name("another.rs").write_text(source)
            manifest = CONTRACT.extract_usage_manifest(root)
            self.assertEqual(manifest["optional_endpoints"], [])
            self.assertEqual(len(manifest["endpoints"]), 1)

    def test_regenerating_cannot_authorize_cloud_routes_in_other_client_layers(self):
        for directory, code in [
            ("client/src/application", 'fn direct() { self.api("GET", "/hosts", None); }'),
            ("client/src/server_access", 'fn relay() { format!("/api/v1/hosts/devices/{id}/screen"); }'),
            ("desktop/app", 'fn direct() { self.api("POST", "/hosts/devices", Some(body)); }'),
            ("mobile/bridge", 'fn tunnel() { format!("/api/v1/hosts/devices/{}/tunnel", id); }'),
        ]:
            with self.subTest(directory), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                file = root / directory / "src" / "direct.rs"
                file.parent.mkdir(parents=True)
                file.write_text(code, encoding="utf-8")
                with contextlib.redirect_stderr(io.StringIO()) as err:
                    result = CONTRACT.main(["--repo-root", tmp, "--generate"])
                self.assertEqual(result, 1)
                self.assertIn(f"{directory}/src/direct.rs:1", err.getvalue())
                self.assertFalse((root / "contracts" / "cloud-api-usage.json").exists())

    def test_committed_desktop_manifest_matches_current_source(self):
        rc = CONTRACT.main(["--repo-root", str(REPO_ROOT), "--check-manifest"])
        self.assertEqual(rc, 0)

    def test_workflows_wire_staging_production_and_release_manifest_checks(self):
        rust_tests = (REPO_ROOT / ".github/workflows/rust-tests.yml").read_text(encoding="utf-8")
        self.assertIn("python3 -B tools/check-cloud-api-contract.py", rust_tests)
        self.assertIn("https://qubits-api.puppyone.ai/openapi.json", rust_tests)

        stable_release = (REPO_ROOT / ".github/workflows/desktop-stable-release.yml").read_text(
            encoding="utf-8"
        )
        self.assertIn("python3 -B tools/check-cloud-api-contract.py", stable_release)
        self.assertIn("https://api.puppyone.ai/openapi.json", stable_release)

        stable_publish = (
            REPO_ROOT / ".github/workflows/desktop-stable-release-publish.yml"
        ).read_text(encoding="utf-8")
        self.assertIn("python3 -B tools/check-cloud-api-contract.py", stable_publish)
        self.assertIn("--release-metadata", stable_publish)
        self.assertIn("cloud-api-usage.json", stable_publish)


if __name__ == "__main__":
    unittest.main()
