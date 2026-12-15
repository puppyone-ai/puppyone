//! A data-defined ACP product from one `agent.json` and an icon: it appears
//! in the provider registry and completes one turn with a fake ACP process.
use super::*;
use crate::agent::application::tests_support::{installed_shell_fixture, run_local};
use crate::agent::contract::provider_catalog;
use crate::agent::runtime::agent_runtime_port::AdapterOptions;
use crate::agent::runtime::agent_runtime_registry::AgentRuntimeRegistry;
use core::prelude::v1::test;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

const PRODUCT_ID: &str = "registry-fixture";

/// An entry in the ACP registry's own format (fields it has and we ignore
/// included).
const AGENT_JSON: &str = r#"{
  "id": "fixture-agent",
  "name": "Fixture Agent",
  "version": "1.2.3",
  "description": "A fake ACP agent for tests.",
  "repository": "https://example.com/fixture-agent",
  "authors": ["PuppyOne tests"],
  "license": "MIT",
  "license_url": "https://example.com/fixture-agent/license",
  "icon": "./icon.svg",
  "distribution": {
    "binary": {
      "darwin-aarch64": { "archive": "https://example.com/fixture.tar.gz", "cmd": "./fixture-agent", "args": ["--acp"], "env": { "FIXTURE_MODE": "registry" } },
      "darwin-x86_64": { "archive": "https://example.com/fixture.tar.gz", "cmd": "./fixture-agent", "args": ["--acp"], "env": { "FIXTURE_MODE": "registry" } },
      "linux-aarch64": { "archive": "https://example.com/fixture.tar.gz", "cmd": "./fixture-agent", "args": ["--acp"], "env": { "FIXTURE_MODE": "registry" } },
      "linux-x86_64": { "archive": "https://example.com/fixture.tar.gz", "cmd": "./fixture-agent", "args": ["--acp"], "env": { "FIXTURE_MODE": "registry" } }
    },
    "npx": { "package": "@example/fixture-agent@1.2.3", "args": ["--acp"] }
  }
}"#;

/// A fake ACP agent over stdio: it answers `initialize`, `session/new` and
/// `session/prompt` (streaming one message chunk first), refuses any other
/// request, and only speaks ACP when started with the entry's `--acp` and env.
const FAKE_AGENT: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "fixture-agent 1.2.3"; exit 0; fi
if [ "${0##*/}" = agy ]; then
  [ "$1" = "acp" ] && [ "$#" = 1 ] || exit 2
  echo started >> "$0.starts"
elif [ "$1" != "--acp" ] || [ "$FIXTURE_MODE" != "registry" ]; then
  echo "not started as the entry says" >&2
  exit 2
fi
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | grep -o '"id":[0-9]*' | head -n 1 | cut -d: -f2)
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1,"agentInfo":{"name":"Fixture Agent","version":"1.2.3"},"agentCapabilities":{},"authMethods":[]}}\n' "$id" ;;
    *'"method":"session/new"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"sessionId":"fixture-session","models":{"currentModelId":"auto","availableModels":[{"id":"auto","name":"Auto"}]}}}\n' "$id" ;;
    *'"method":"session/prompt"'*)
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"fixture-session","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hello from the registry fixture"}}}}\n'
      printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id" ;;
    *)
      if [ -n "$id" ] && ! printf '%s' "$line" | grep -q '"result"'; then
        printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"Method not found"}}\n' "$id"
      fi ;;
  esac
done
"#;

struct Fixture {
    _root: tempfile::TempDir,
    entry_dir: std::path::PathBuf,
    install_dir: std::path::PathBuf,
    workspace: std::path::PathBuf,
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let entry_dir = root.path().join("registry/fixture-agent");
    let install_dir = root.path().join("installed/fixture-agent/1.2.3");
    let workspace = root.path().join("workspace");
    std::fs::create_dir_all(&entry_dir).unwrap();
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(entry_dir.join("agent.json"), AGENT_JSON).unwrap();
    std::fs::write(
        entry_dir.join("icon.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="7"/></svg>"#,
    )
    .unwrap();
    installed_shell_fixture(&install_dir.join("fixture-agent"), FAKE_AGENT);
    Fixture {
        _root: root,
        entry_dir,
        install_dir,
        workspace,
    }
}

fn product(fixture: &Fixture) -> AcpRegistryProduct {
    let json = std::fs::read_to_string(fixture.entry_dir.join("agent.json")).unwrap();
    AcpRegistryProduct::from_agent_json(PRODUCT_ID, &json, &fixture.entry_dir)
        .unwrap()
        .with_install_dir(&fixture.install_dir)
}

#[test]
fn one_entry_and_an_icon_register_a_chat_product() {
    let fixture = fixture();
    let product = product(&fixture);
    // The built-in products load first, so registering one more appends.
    crate::install();
    provider_catalog::register_provider(product.provider_spec());

    let spec = provider_catalog::lookup_provider(PRODUCT_ID).expect("registered");
    assert_eq!(spec.id.as_str(), PRODUCT_ID);
    assert_eq!(spec.registry_id.as_deref(), Some("fixture-agent"));
    assert_eq!(spec.display_name, "Fixture Agent");
    assert_eq!(spec.icon_key, PRODUCT_ID);
    assert!(spec.capabilities.chat && !spec.capabilities.terminal && !spec.capabilities.cloud);
    let icon = std::path::Path::new(spec.brand.light_asset.as_ref());
    assert_eq!(icon, fixture.entry_dir.join("icon.svg"));
    assert!(icon.is_file());
    // The registry's own ID is not ours.
    assert!(provider_catalog::lookup_provider("fixture-agent").is_none());
    // The built-in products are still there.
    assert!(provider_catalog::lookup_provider("hermes").is_some());
}

#[test]
fn entries_are_checked_and_start_from_the_installed_binary_then_npx() {
    let fixture = fixture();
    let bad_id = AcpRegistryProduct::from_agent_json("Fixture", AGENT_JSON, &fixture.entry_dir);
    assert!(bad_id.is_err());
    let escaping_icon = AGENT_JSON.replace("./icon.svg", "../icon.svg");
    assert!(
        AcpRegistryProduct::from_agent_json(PRODUCT_ID, &escaping_icon, &fixture.entry_dir)
            .is_err()
    );

    let installed = product(&fixture).launch(Some("darwin-aarch64")).unwrap();
    assert_eq!(
        installed.executable,
        LaunchExecutable::Installed(fixture.install_dir.join("fixture-agent"))
    );
    assert_eq!(installed.args, ["--acp"]);
    let not_installed =
        AcpRegistryProduct::from_agent_json(PRODUCT_ID, AGENT_JSON, &fixture.entry_dir).unwrap();
    let npx = not_installed.launch(Some("darwin-aarch64")).unwrap();
    assert_eq!(npx.executable, LaunchExecutable::OnPath("npx".into()));
    assert_eq!(npx.runner_args, ["-y", "@example/fixture-agent@1.2.3"]);
    assert_eq!(npx.args, ["--acp"]);
    let binary_only = AGENT_JSON.replace(
        r#""npx": { "package": "@example/fixture-agent@1.2.3", "args": ["--acp"] }"#,
        r#""uvx": null"#,
    );
    let binary_only =
        AcpRegistryProduct::from_agent_json(PRODUCT_ID, &binary_only, &fixture.entry_dir).unwrap();
    assert!(binary_only.launch(Some("darwin-aarch64")).is_none());
}

#[test]
fn the_registry_product_completes_one_turn_through_the_generic_acp_adapter() {
    let fixture = fixture();
    let definition =
        create_acp_registry_runtime_definition(product(&fixture), None, None, None).unwrap();
    run_local(async {
        let registry = AgentRuntimeRegistry::new(vec![definition], Some(PRODUCT_ID), None).unwrap();
        let descriptor = registry
            .descriptors()
            .into_iter()
            .find(|descriptor| descriptor["id"] == PRODUCT_ID)
            .expect("descriptor");
        assert_eq!(descriptor["displayName"], "Fixture Agent");

        let rows = registry.discover(true, Some(PRODUCT_ID)).await;
        let readiness = rows[0].readiness.clone();
        assert_eq!(readiness["status"], "ready", "{readiness}");
        assert_eq!(readiness["version"], "1.2.3");
        assert_eq!(readiness["environment"]["FIXTURE_MODE"], "registry");

        assert_chat_turn(&registry, PRODUCT_ID, readiness, &fixture.workspace).await;
        registry.dispose().await.unwrap();
    });
}

/// The user's own CLI, found on `PATH` (PuppyOne's `command` distribution).
const COMMAND_JSON: &str = r#"{
  "id": "own-cli",
  "name": "Own CLI",
  "version": "0.1.0",
  "distribution": { "command": { "cmd": "own-cli", "args": ["acp"] }, "npx": { "package": "own-cli" } }
}"#;

#[test]
fn a_command_entry_starts_the_users_own_cli_before_any_runner() {
    let fixture = fixture();
    let product =
        AcpRegistryProduct::from_agent_json("own-cli", COMMAND_JSON, &fixture.entry_dir).unwrap();
    let launch = product.launch(Some("darwin-aarch64")).unwrap();
    assert_eq!(
        launch.executable,
        LaunchExecutable::UserInstalled("own-cli".into())
    );
    assert!(launch.runner_args.is_empty());
    assert_eq!(launch.args, ["acp"]);
    // An installed registry binary still comes first.
    let both = AGENT_JSON.replace(
        r#""npx": {"#,
        r#""command": { "cmd": "fixture-agent", "args": ["--acp"] }, "npx": {"#,
    );
    let installed = AcpRegistryProduct::from_agent_json(PRODUCT_ID, &both, &fixture.entry_dir)
        .unwrap()
        .with_install_dir(&fixture.install_dir)
        .launch(Some("darwin-aarch64"))
        .unwrap();
    assert!(matches!(
        installed.executable,
        LaunchExecutable::Installed(_)
    ));
    // A command that would leave PATH lookup is refused.
    let escaping = COMMAND_JSON.replace(r#""cmd": "own-cli""#, r#""cmd": "../own-cli""#);
    assert!(AcpRegistryProduct::from_agent_json("own-cli", &escaping, &fixture.entry_dir).is_err());
}

#[test]
fn every_built_in_data_entry_is_a_registered_chat_product_with_a_bundled_icon() {
    crate::install();
    let entries = po_contracts::acp_agents::builtin_acp_agents();
    let bundles = builtin_bundles();
    assert_eq!(bundles.len(), entries.len());
    for (entry, bundle) in entries.iter().zip(&bundles) {
        let spec = provider_catalog::lookup_provider(entry.id).expect("registered");
        assert_eq!(spec, bundle.spec);
        assert!(spec.capabilities.chat && !spec.capabilities.terminal && !spec.capabilities.cloud);
        let icon = spec.brand.light_asset.as_ref();
        assert!(
            icon.starts_with(&format!("agents/acp/{}/", entry.id)),
            "{icon}"
        );
        assert!(
            po_contracts::acp_agents::asset(icon).is_some(),
            "{icon} is bundled"
        );
        assert!(bundle.runtimes.is_some());
    }
}

#[test]
fn built_in_data_products_join_the_runtime_registry() {
    run_local(async {
        let host =
            crate::agent::host::create_agent_runtime_host::create_default_agent_runtime_host(
                Default::default(),
            )
            .unwrap();
        let ids: Vec<String> = host
            .descriptors()
            .iter()
            .map(|d| d["id"].as_str().unwrap().to_string())
            .collect();
        for entry in po_contracts::acp_agents::builtin_acp_agents() {
            assert!(
                ids.iter().any(|id| id == entry.id),
                "{} in {ids:?}",
                entry.id
            );
        }
        host.dispose().await.unwrap();
    });
}

#[test]
fn antigravity_is_a_data_product_that_runs_agy_acp() {
    crate::install();
    let spec = provider_catalog::lookup_provider("antigravity").expect("antigravity registered");
    assert_eq!(spec.display_name, "Antigravity");
    assert!(spec.capabilities.chat);
    let entry = po_contracts::acp_agents::builtin_acp_agents()
        .iter()
        .find(|entry| entry.id == "antigravity")
        .unwrap();
    let product = AcpRegistryProduct::from_agent_json(
        entry.id,
        entry.agent_json().unwrap(),
        std::path::Path::new(&entry.asset_dir()),
    )
    .unwrap();
    let launch = product.launch(current_platform_key().as_deref()).unwrap();
    assert_eq!(
        launch.executable,
        LaunchExecutable::UserInstalled("agy".into())
    );
    assert_eq!(launch.args, ["acp"]);
}

#[test]
fn antigravity_is_discoverable_in_the_local_chat_picker_and_host() {
    use crate::agent::contract::local_installation::{Locator, local_agents};
    use crate::agent::host::provider_registry::builtin_installation_definitions;
    use crate::agent::tooling::installation::installation_definition::{
        NameSpec, define_local_agent_installation,
    };

    crate::install();
    let local = local_agents()
        .iter()
        .find(|agent| agent.id == "antigravity")
        .expect("desktop local chat inventory");
    assert_eq!(local.runtime.canonical_id(), local.id);
    assert_eq!(local.label, "Antigravity");
    let Locator::Path(names) = local.locator else {
        panic!("expected a CLI on PATH");
    };
    assert_eq!(names, ["agy"]);

    let definition = builtin_installation_definitions()
        .into_iter()
        .find(|definition| definition.id == local.id)
        .expect("Host installation discovery");
    let definition = define_local_agent_installation(definition).unwrap();
    assert_eq!(definition.executable_names, [NameSpec::from("agy")]);
    assert!(definition.search_path);
    let spec = provider_catalog::lookup_provider(local.id).unwrap();
    assert_eq!(spec.sign_in_args, ["login"]);
    let offline = po_provider_catalog::acp_specs::builtin_acp_specs()
        .into_iter()
        .find(|candidate| candidate.id == spec.id)
        .unwrap();
    assert_eq!(spec, offline, "the Host and the offline client must agree");
}

async fn assert_chat_turn(
    registry: &AgentRuntimeRegistry,
    id: &str,
    readiness: Value,
    workspace: &std::path::Path,
) {
    let events: Rc<RefCell<Vec<Value>>> = Rc::default();
    let recorded = events.clone();
    let adapter = registry
        .create_adapter(
            id,
            AdapterOptions {
                readiness,
                workspace_root: workspace.to_string_lossy().into_owned(),
                on_event: Rc::new(move |event| recorded.borrow_mut().push(event)),
                on_exit: Rc::new(|_| {}),
                on_session_persisted: None,
                sandbox_folder_root: None,
            },
        )
        .unwrap();
    adapter
        .bootstrap_session(json!({ "kind": "create" }))
        .await
        .unwrap();
    adapter
        .start_turn(crate::agent::runtime::adapter_commands::command(
            json!({ "prompt": "hello" }),
        ))
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !events
        .borrow()
        .iter()
        .any(|e| e["type"] == "turn.completed")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "no turn.completed: {:?}",
            events.borrow()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let emitted = serde_json::to_string(&*events.borrow()).unwrap();
    assert!(
        emitted.contains("Hello from the registry fixture"),
        "{emitted}"
    );
    assert!(!events.borrow().iter().any(|e| e["type"] == "turn.failed"));
    adapter.dispose().await.unwrap();
}

#[test]
fn antigravity_uses_the_host_login_path_and_completes_a_turn() {
    use crate::agent::host::create_agent_runtime_host::{
        DefaultRuntimeHostOptions, create_default_agent_runtime_host,
    };
    use crate::agent::runtime::adapter_commands::AdapterCommand;
    use crate::agent::tooling::discovery::command_environment::{
        CachedCommandEnvironment, EnvironmentSnapshot,
    };
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("login shell bin");
    let executable = bin.join("agy");
    installed_shell_fixture(&executable, FAKE_AGENT);
    let env = CachedCommandEnvironment::new(
        Some(Rc::new(move |mut environment, _, _, _| {
            environment.insert("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()));
            Box::pin(async move {
                Ok(EnvironmentSnapshot {
                    environment,
                    complete: true,
                    source: "provided".into(),
                    reason_code: None,
                })
            })
        })),
        None,
        None,
    );
    run_local(async {
        let host = create_default_agent_runtime_host(DefaultRuntimeHostOptions {
            command_environment: Some(env),
            ..Default::default()
        })
        .unwrap();
        let rows = host.discover(true, Some("antigravity")).await;
        let readiness = rows[0].readiness.clone();
        assert_eq!(
            readiness["executablePath"],
            executable.to_string_lossy().as_ref()
        );
        assert_eq!(readiness["status"], "ready");
        let inspector = host
            .create_adapter(
                "antigravity",
                AdapterOptions {
                    readiness: readiness.clone(),
                    workspace_root: root.path().to_string_lossy().into_owned(),
                    on_event: Rc::new(|_| {}),
                    on_exit: Rc::new(|_| {}),
                    on_session_persisted: None,
                    sandbox_folder_root: None,
                },
            )
            .unwrap();
        let inspection = inspector.inspect().await.unwrap().to_value();
        assert_eq!(inspection["models"][0]["model"], "auto");
        inspector.dispose().await.unwrap();

        assert_chat_turn(&host, "antigravity", readiness, root.path()).await;
        assert_eq!(
            std::fs::read_to_string(executable.with_extension("starts")).unwrap(),
            "started\n",
            "the first message should reuse the inspected process"
        );
        host.dispose().await.unwrap();
    });
}
