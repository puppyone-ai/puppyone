use super::*;
use core::prelude::v1::test;
use serde_json::json;

const CODEX_EVENTS: &[&str] = &["PreToolUse", "PostToolUse", "SessionEnd"];
const CLAUDE_EVENTS: &[&str] = &[
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "SessionEnd",
];
const CURSOR_MATCHER: &str = "Read|Write|Grep|Delete";
const CURSOR_EVENTS: &[(&str, Option<&str>)] = &[
    ("preToolUse", Some(CURSOR_MATCHER)),
    ("postToolUse", Some(CURSOR_MATCHER)),
    ("postToolUseFailure", Some(CURSOR_MATCHER)),
    ("sessionEnd", None),
];

/// Every activity test registers this same set, so parallel tests agree.
pub(in crate::platform::agent_activity) fn install_fixture_hooks() {
    register_hook_specs(vec![
        HookRegistrationSpec {
            provider_id: "codex",
            display_name: "Codex",
            configurable: true,
            config_rel_path: Some(".codex/hooks.json"),
            format: Some(HookFormat::Json(CODEX_EVENTS)),
        },
        HookRegistrationSpec {
            provider_id: "claude",
            display_name: "Claude Code",
            configurable: true,
            config_rel_path: Some(".claude/settings.json"),
            format: Some(HookFormat::Json(CLAUDE_EVENTS)),
        },
        HookRegistrationSpec {
            provider_id: "cursor",
            display_name: "Cursor Agent CLI",
            configurable: true,
            config_rel_path: Some(".cursor/hooks.json"),
            format: Some(HookFormat::VersionedMatcherJson {
                events: CURSOR_EVENTS,
                schema_error_prefix: "AGENT_ACTIVITY_CURSOR_CONFIG",
            }),
        },
        HookRegistrationSpec {
            provider_id: "opencode",
            display_name: "OpenCode",
            configurable: false,
            config_rel_path: None,
            format: None,
        },
        HookRegistrationSpec {
            provider_id: "pi",
            display_name: "Pi Agent",
            configurable: false,
            config_rel_path: None,
            format: None,
        },
        HookRegistrationSpec {
            provider_id: "hermes",
            display_name: "Hermes Agent",
            configurable: false,
            config_rel_path: None,
            format: None,
        },
    ]);
}

fn registration(home: &Path) -> Registration {
    install_fixture_hooks();
    Registration {
        home: home.into(),
        bridge: Bridge {
            dir: home.join("data/agent-activity/bridge/current"),
            executable: home.join("PuppyOne's app/puppy-one-rust"),
        },
    }
}

fn read(path: PathBuf) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn enabling_adds_only_owned_entries_and_disabling_restores_the_file() {
    let home = tempfile::tempdir().unwrap();
    let r = registration(home.path());
    let settings = home.path().join(".claude/settings.json");
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let original = "{\n  \"model\": \"opus\",\n  \"hooks\": {\n    \"PreToolUse\": [\n      {\n        \"matcher\": \"Bash\",\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \"command\": \"mine\"\n          }\n        ]\n      }\n    ]\n  },\n  \"theme\": \"dark\"\n}\n";
    std::fs::write(&settings, original).unwrap();
    assert_eq!(r.inspect("claude"), Enrollment::NotConfigured);
    assert_eq!(r.set_enabled("claude", true), Ok(Enrollment::Enabled));
    let value = read(settings.clone());
    let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["model", "hooks", "theme"]);
    assert_eq!(
        value["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        "mine"
    );
    let owned = &value["hooks"]["PreToolUse"][1]["hooks"][0];
    assert_eq!(owned["timeout"], 2);
    #[cfg(not(windows))]
    assert!(
        owned["command"]
            .as_str()
            .unwrap()
            .ends_with("puppyone-native-agent-hook' --provider claude")
    );
    #[cfg(windows)]
    assert!(
        owned["command"]
            .as_str()
            .unwrap()
            .ends_with("puppyone-native-agent-hook.cmd\" --provider claude")
    );
    assert_eq!(value["hooks"]["SessionEnd"][0]["hooks"][0], *owned);
    assert!(r.bridge.is_current());
    let script = std::fs::read_to_string(r.bridge.path()).unwrap();
    #[cfg(not(windows))]
    assert!(script.contains("PuppyOne'\"'\"'s app/puppy-one-rust' --agent-activity-hook \"$@\""));
    #[cfg(windows)]
    assert!(
        script.contains("PuppyOne's app")
            && script.contains("--agent-activity-hook %*")
            && script.contains("exit /b 0")
    );
    let before = std::fs::read_to_string(&settings).unwrap();
    assert_eq!(r.set_enabled("claude", true), Ok(Enrollment::Enabled));
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
    assert_eq!(
        r.set_enabled("claude", false),
        Ok(Enrollment::NotConfigured)
    );
    assert_eq!(std::fs::read_to_string(&settings).unwrap(), original);
}

#[test]
fn a_missing_config_is_created_and_a_moved_bridge_needs_repair() {
    let home = tempfile::tempdir().unwrap();
    let r = registration(home.path());
    assert_eq!(r.set_enabled("codex", true), Ok(Enrollment::Enabled));
    let hooks = read(home.path().join(".codex/hooks.json"));
    assert_eq!(hooks["hooks"].as_object().unwrap().len(), 3);
    assert!(r.is_enabled("codex"));
    assert!(r.has_any_enabled());
    let moved = Registration {
        bridge: Bridge {
            executable: home.path().join("moved"),
            ..r.bridge.clone()
        },
        ..r.clone()
    };
    let status = |r: &Registration| {
        r.snapshot()
            .into_iter()
            .find(|p| p.provider_id == "codex")
            .unwrap()
            .enrollment
    };
    assert_eq!(status(&moved), Enrollment::NeedsRepair);
    assert!(moved.is_enabled("codex"));
    assert_eq!(status(&moved), Enrollment::Enabled);
    assert_eq!(r.set_enabled("codex", false), Ok(Enrollment::NotConfigured));
    assert_eq!(read(home.path().join(".codex/hooks.json")), json!({}));
    let snapshot = r.snapshot();
    assert_eq!(snapshot.len(), 6);
    assert_eq!(snapshot[3].enrollment, Enrollment::BasicOnly);
    assert!(!snapshot[3].configurable);
    assert_eq!(
        r.set_enabled("pi", true),
        Err("AGENT_ACTIVITY_PROVIDER_BASIC_ONLY".into())
    );
}

#[test]
fn invalid_or_changed_entries_are_never_overwritten() {
    let home = tempfile::tempdir().unwrap();
    let r = registration(home.path());
    let path = home.path().join(".codex/hooks.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{ not json").unwrap();
    assert_eq!(r.inspect("codex"), Enrollment::NeedsRepair);
    assert_eq!(
        r.set_enabled("codex", true),
        Err("AGENT_ACTIVITY_CONFIG_INVALID_JSON".into())
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
    let stale = json!({ "hooks": { "PreToolUse": [{ "hooks": [{ "type": "command", "command": "/old/puppyone-native-agent-hook --provider codex", "timeout": 2 }] }] } });
    std::fs::write(&path, stale.to_string()).unwrap();
    assert_eq!(r.inspect("codex"), Enrollment::NeedsRepair);
    assert_eq!(
        r.set_enabled("codex", true),
        Err("AGENT_ACTIVITY_CONFIG_CONFLICT".into())
    );
    let electron = json!({ "hooks": { "PreToolUse": [{ "hooks": [{ "type": "command", "command": "node puppyone-agent-hook.mjs --provider codex", "timeout": 2 }] }] } });
    std::fs::write(&path, electron.to_string()).unwrap();
    assert_eq!(r.inspect("codex"), Enrollment::NotConfigured);
}

#[test]
fn cursor_hooks_use_the_cli_schema() {
    let home = tempfile::tempdir().unwrap();
    let r = registration(home.path());
    let path = home.path().join(".cursor/hooks.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"hooks":{"stop":[{"command":"mine"}]}}"#).unwrap();
    assert_eq!(r.set_enabled("cursor", true), Ok(Enrollment::Enabled));
    let value = read(path.clone());
    assert_eq!(value["version"], 1);
    assert_eq!(value["hooks"]["stop"][0]["command"], "mine");
    assert_eq!(value["hooks"]["preToolUse"][0]["matcher"], CURSOR_MATCHER);
    assert!(value["hooks"]["sessionEnd"][0].get("matcher").is_none());
    assert_eq!(
        r.set_enabled("cursor", false),
        Ok(Enrollment::NotConfigured)
    );
    assert_eq!(
        read(path.clone()),
        json!({ "version": 1, "hooks": { "stop": [{ "command": "mine" }] } })
    );
    std::fs::write(&path, r#"{"version":2}"#).unwrap();
    assert_eq!(r.inspect("cursor"), Enrollment::NeedsRepair);
    assert_eq!(
        r.set_enabled("cursor", true),
        Err("AGENT_ACTIVITY_CURSOR_CONFIG_UNSUPPORTED_VERSION".into())
    );
}
