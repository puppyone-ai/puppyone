//! The shipped setup routes live in each product's folder and reach the
//! platform registry only through the composition root. These tests pin the
//! registered catalog to the TypeScript oracle and the reviewed recipes.
use super::install as ensure_builtin_providers_registered;
use crate::platform::local_agent_setup::{
    Algorithm, Found, Observation, ObservationFailure, ObservationStatus, Request, Strategy,
    Surface, advise, companion, route, routes,
};
use core::prelude::v1::test;

#[path = "catalog_inventory_tests.rs"]
mod inventory;
#[path = "catalog_engine_tests.rs"]
mod engine_registry;
#[test]
fn routes_follow_the_catalog_and_recipes_are_platform_qualified() {
    ensure_builtin_providers_registered();
    let names: Vec<_> = routes().iter().map(|r| r.display_name).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    let codex = route("codex").unwrap().recipe("darwin", "arm64").unwrap();
    assert_eq!(codex.binary, "vendor/aarch64-apple-darwin/bin/codex");
    assert!(route("codex").unwrap().recipe("linux", "x64").is_none());
    assert!(route("claude").unwrap().recipe("darwin", "arm64").is_none());
    // The product's hex digest, re-encoded.
    use base64::Engine as _;
    let cursor = route("cursor").unwrap().recipe("darwin", "arm64").unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(cursor.digest)
        .unwrap();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "4e67b9ac80cc4a56e0a91b3b437894e0ba489ef7ec37f120d8084d2bfd02095d"
    );
    let x64 = route("cursor").unwrap().recipe("darwin", "x64").unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(x64.digest)
        .unwrap();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "f4298af7114a57ce317ddc13a49c273e1113b027e3e6b7a0769b8ef3565e6897"
    );
    for digest in [
        codex.digest,
        route("codex")
            .unwrap()
            .recipe("darwin", "x64")
            .unwrap()
            .digest,
    ] {
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(digest)
                .unwrap()
                .len(),
            64
        );
    }
    assert!(
        !route("workbuddy-china")
            .unwrap()
            .supports(Surface::Terminal)
    );
}
fn oracle() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../../../../fixtures/local-agent-setup-oracle.json"
    ))
    .unwrap()
}
#[test]
fn actual_typescript_setup_advice_preserves_every_evidence_state_and_suppression_policy() {
    ensure_builtin_providers_registered();
    use serde_json::{Value, json};
    for case in oracle()["advice"].as_array().unwrap() {
        let input = &case["input"];
        let request = &input["request"];
        let strings = |v: &Value| {
            v.as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        let eligible = strings(&request["eligibleInstallationIds"]);
        let hidden = strings(&request["hiddenAgentIds"]);
        let dismissed = strings(&request["preferences"]["dismissedSetupIds"]);
        let snoozed =
            serde_json::from_value(request["preferences"]["snoozedUntil"].clone()).unwrap();
        let eligible = eligible.iter().map(String::as_str).collect::<Vec<_>>();
        let request = Request {
            surface: match request["surface"].as_str().unwrap() {
                "chat" => Surface::Chat,
                "terminal" => Surface::Terminal,
                _ => panic!("invalid surface"),
            },
            eligible: &eligible,
            hidden: &hidden,
            enabled: request["preferences"]["enabled"].as_bool().unwrap(),
            dismissed: &dismissed,
            snoozed_until: &snoozed,
        };
        let observations = input["installations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| Observation {
                id: o["agentId"].as_str().unwrap().into(),
                status: match o["status"].as_str().unwrap() {
                    "found" => ObservationStatus::Found,
                    "not-found" => ObservationStatus::NotFound,
                    "failed" => ObservationStatus::Failed,
                    "unknown" => ObservationStatus::Unknown,
                    _ => panic!("invalid observation"),
                },
                failure: match o["reasonCode"].as_str() {
                    Some("environment-unavailable") => {
                        Some(ObservationFailure::EnvironmentUnavailable)
                    }
                    Some("context-error") => Some(ObservationFailure::ContextError),
                    Some(_) => Some(ObservationFailure::Product),
                    None => None,
                },
            })
            .collect::<Vec<_>>();
        let companions = input["companions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                (
                    route(c["companionId"].as_str().unwrap()).unwrap().id,
                    match c["status"].as_str().unwrap() {
                        "present" => companion::Presence::Present,
                        "not-found" => companion::Presence::NotFound,
                        "unknown" => companion::Presence::Unknown,
                        "unsupported" => companion::Presence::Unsupported,
                        _ => panic!("invalid companion evidence"),
                    },
                )
            })
            .collect::<Vec<_>>();
        let suppressed = strings(&input["suppressed"]).into_iter().collect();
        let entries = advise(
            &request,
            input["platform"].as_str().unwrap(),
            &observations,
            &companions,
            input["now"].as_u64().unwrap(),
            &suppressed,
        );
        let actual = entries.iter().map(|e| json!({
            "setupId":e.setup_id,"installationId":e.setup_id,"displayName":e.display_name,
            "strategy":match e.strategy {Strategy::ExternalCli=>"external-cli",Strategy::AppBundledRuntime=>"app-bundled-runtime",Strategy::CompanionManagedRuntime=>"companion-managed-runtime"},
            "status":match e.status {Found::Found=>"found",Found::NotFound=>"not-found",Found::Unknown=>"unknown"},
            "companionPresent":e.companion_present,"recommended":e.recommended,
        })).collect::<Vec<_>>();
        assert_eq!(json!(actual), case["expected"], "{}", case["name"]);
    }
}

#[test]
fn actual_typescript_platform_matrix_preserves_guided_and_automatic_capabilities() {
    ensure_builtin_providers_registered();
    use serde_json::json;
    for case in oracle()["capabilities"].as_array().unwrap() {
        let platform = case["platform"].as_str().unwrap();
        let arch = case["arch"].as_str().unwrap();
        let mut registered = routes()
            .iter()
            .filter(|r| r.platforms.contains(&platform))
            .map(|r| r.id)
            .collect::<Vec<_>>();
        registered.sort();
        assert_eq!(json!(registered), case["registered"], "{platform}/{arch}");
        for expected in case["agents"].as_array().unwrap() {
            let r = route(expected["id"].as_str().unwrap()).unwrap();
            let supported = r.platforms.contains(&platform);
            let recipe = r.recipe(platform,arch).map(|r| json!({
                "setupId":r.setup_id,"version":r.version,"entry":r.entry,"binary":r.binary,
                "artifact":{"url":r.url,"algorithm":match r.algorithm {Algorithm::Sha256=>"sha256",Algorithm::Sha512=>"sha512"},"digest":r.digest},
            }));
            let actual = json!({"id":r.id,"chat":supported&&r.supports(Surface::Chat),"terminal":supported&&r.supports(Surface::Terminal),"companionDiscovery":supported&&platform=="darwin"&&r.companion.is_some(),"automaticInstall":recipe.is_some(),"recipe":recipe});
            assert_eq!(actual, *expected, "{platform}/{arch}/{}", r.id);
        }
    }
}

/// What the product-free layers derive from the registered providers equals
/// the lists they used to spell out by hand.
#[test]
fn derived_lists_match_the_lists_they_replace() {
    use crate::agent::contract::provider_catalog as catalog;
    use po_platform::platform::sandbox::agent_state_paths;
    use po_transport::protocol;
    ensure_builtin_providers_registered();
    // The host protocol contract's launchers, and their order.
    let contract: serde_json::Value = serde_json::from_str(protocol::CONTRACT).unwrap();
    let pinned: Vec<String> = contract["transport"]["execution"]["launchers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(protocol::launchers(), pinned);
    assert!(protocol::is_agent_launcher("hermes"));
    assert!(!protocol::is_agent_launcher("shell"));
    assert!(!protocol::is_agent_launcher("workbuddy"));
    assert_eq!(protocol::default_agent_launcher(), Some("pi"));
    // Another computer's Agent picker (`AGENT_LAUNCHERS`): Claude Code first.
    assert_eq!(
        catalog::remote_launcher_ids(),
        ["claude", "codex", "cursor", "opencode", "pi", "hermes"]
    );
    // What a sandboxed Agent may write under home.
    assert_eq!(
        agent_state_paths("claude"),
        [".claude", ".claude.json", ".config/claude"]
    );
    assert_eq!(
        agent_state_paths("opencode"),
        [
            ".config/opencode",
            ".local/share/opencode",
            ".local/state/opencode"
        ]
    );
    assert_eq!(
        agent_state_paths("workbuddy"),
        [".workbuddy", ".workbuddy-ai"]
    );
    assert!(agent_state_paths("shell").is_empty());
    // The environment a sandboxed launcher keeps.
    assert_eq!(
        catalog::sandbox_env_prefixes("claude"),
        ["CLAUDE_", "ANTHROPIC_", "DISABLE_", "MCP_"]
    );
    assert_eq!(catalog::sandbox_env_prefixes("puppyone-agent"), ["PI_"]);
    assert!(catalog::sandbox_env_prefixes("shell").is_empty());
    // `LOCAL_AGENT_INSTALLATION_IDS`.
    let mut ids = catalog::local_installation_ids();
    let data = inventory::bundled_command_ids();
    for id in &data {
        assert_eq!(ids.iter().filter(|name| name == id).count(), 1, "{id}");
    }
    ids.retain(|id| !data.contains(&id.as_str()));
    ids.sort();
    assert_eq!(
        ids,
        [
            "claude",
            "codex",
            "cursor",
            "hermes",
            "opencode",
            "pi",
            "workbuddy-china",
            "workbuddy-international"
        ]
    );
    // Only a product usable solely through its channels is ambiguous.
    let channels: Vec<String> = catalog::channel_variants("workbuddy")
        .unwrap()
        .into_iter()
        .map(|v| v.local_agent_id.into_owned())
        .collect();
    assert_eq!(channels, ["workbuddy-china", "workbuddy-international"]);
    assert!(catalog::channel_variants("hermes").is_none());
    assert!(catalog::channel_variants("workbuddy-china").is_none());
    // Terminal launcher names.
    assert_eq!(
        catalog::lookup_provider("opencode")
            .unwrap()
            .terminal_launcher_name_key
            .as_deref(),
        Some("terminal.launcher.opencode.name")
    );
}

/// The local chat inventory keeps its catalog order and every product's
/// locator.
#[test]
fn the_local_inventory_is_every_product_entry_in_label_order() {
    use crate::agent::connections::legacy_local_agent_inventory::{Locator, local_agents};
    let agents = local_agents();
    let data = inventory::bundled_command_ids();
    let ids: Vec<&str> = agents.iter().map(|a| a.id).filter(|id| !data.contains(id)).collect();
    assert_eq!(
        ids,
        [
            "claude",
            "codex",
            "cursor",
            "hermes",
            "opencode",
            "pi",
            "workbuddy-china",
            "workbuddy-international"
        ]
    );
    let cursor = agents.iter().find(|a| a.id == "cursor").unwrap();
    assert!(matches!(cursor.locator, Locator::Path(names) if names == ["cursor-agent", "agent"]));
    assert!(
        agents
            .iter()
            .all(|a| a.runtime.canonical_id() != "puppyone-agent")
    );
}

/// The cloud computer's CLIs sign in where their person is not: each has a
/// sign-in that needs no browser on that computer (a device code, or a link
/// whose code is pasted back), and keeps what it signs in with in its own
/// state, which its sandbox lets it write.
#[test]
fn the_cloud_clis_sign_in_from_another_computer() {
    ensure_builtin_providers_registered();
    use crate::agent::contract::provider_catalog::{credential_dirs, remote_sign_in_args};
    assert_eq!(
        remote_sign_in_args("codex"),
        Some(&["login", "--device-auth"][..])
    );
    assert_eq!(remote_sign_in_args("claude"), Some(&["auth", "login"][..]));
    assert_eq!(
        remote_sign_in_args("copilot"),
        Some(&["login", "--device-code"][..])
    );
    assert_eq!(remote_sign_in_args("opencode"), None);
    assert_eq!(credential_dirs("github-copilot"), [".copilot"]);
}
