use super::*;
fn local() -> ModelConnection {
    ModelConnection {
        id: uuid::Uuid::new_v4().to_string(),
        name: "Test local".into(),
        endpoint: "http://localhost:11434".into(),
        manual_context_window: Some(4096),
        ..Default::default()
    }
}
#[test]
fn concurrent_edit_and_delete_do_not_resurrect_or_retire_active_credentials() {
    let old = ModelConnection {
        auth: Auth::Bearer,
        credential_id: Some("old-key".into()),
        generation: "revision-1".into(),
        ..local()
    };
    assert!(check_generation(Some(&old), "revision-1").is_ok());
    assert!(check_generation(Some(&old), "revision-0").is_err());
    assert!(check_generation(None, "revision-1").is_err());
    assert!(check_generation(None, "").is_ok());
    assert_eq!(
        retired_credential(Some(&old), std::slice::from_ref(&old)),
        None
    );
    let mut replacement = old.clone();
    replacement.credential_id = Some("new-key".into());
    assert_eq!(
        retired_credential(Some(&old), &[replacement]),
        Some("old-key")
    );
    assert_eq!(retired_credential(Some(&old), &[]), Some("old-key"));
    let keyless = ModelConnection {
        credential_id: None,
        ..old
    };
    assert_eq!(retired_credential(Some(&keyless), &[]), None);
}
/// `connectionService.test.mjs`: "canonicalizes loopback and
/// reverse-proxy prefixes without duplicate v1" and "rejects unsafe
/// endpoint".
#[test]
fn base_urls_are_canonical_and_unsafe_endpoints_are_rejected() {
    assert_eq!(
        normalize_base_url("http://localhost:1234/v1/").unwrap(),
        "http://127.0.0.1:1234/v1"
    );
    assert_eq!(
        normalize_base_url("https://example.com/proxy/v1").unwrap(),
        "https://example.com/proxy/v1"
    );
    assert_eq!(
        normalize_base_url("http://127.0.0.1:11434").unwrap(),
        "http://127.0.0.1:11434/v1"
    );
    assert_eq!(
        normalize_base_url("http://[::1]:8000/").unwrap(),
        "http://[::1]:8000/v1"
    );
    for url in [
        "http://example.com",
        "https://user:password@example.com",
        "file:///tmp/model",
        "https://example.com?key=secret",
        "https://example.com#key",
        "https://example.com/a b",
        "http://127.0.0.1.example.com",
    ] {
        assert!(normalize_base_url(url).is_err(), "{url}");
    }
}
/// "does not accept … invalid contexts as configuration", "requires Key
/// confirmation when the endpoint changes" and the `auth: none` path.
#[test]
fn saving_checks_the_configuration_and_keeps_keys_write_only() {
    let (saved, key) = parse_save(local(), None, None).unwrap();
    assert_eq!(saved.endpoint, "http://127.0.0.1:11434/v1");
    assert_eq!(key, None);
    for context in [1023, 10_000_001] {
        let invalid = ModelConnection {
            manual_context_window: Some(context),
            ..local()
        };
        assert_eq!(
            parse_save(invalid, None, None).unwrap_err(),
            "INVALID_CONTEXT"
        );
    }
    let blank = ModelConnection {
        name: "  ".into(),
        ..local()
    };
    assert!(parse_save(blank, None, None).is_err());
    let models = ModelConnection {
        default_model_id: Some(" qwen3 ".into()),
        manual_model_id: Some(String::new()),
        ..local()
    };
    let (models, _) = parse_save(models, None, None).unwrap();
    assert_eq!(
        (models.default_model_id.as_deref(), models.manual_model_id),
        (Some("qwen3"), None)
    );
    // A Key beginning with ! is opaque data; short or multi-line keys are not keys.
    let bearer = ModelConnection {
        auth: Auth::Bearer,
        ..local()
    };
    let (_, key) = parse_save(bearer.clone(), Some("!echo-not-executed".into()), None).unwrap();
    assert_eq!(key.as_deref(), Some("!echo-not-executed"));
    for key in ["short", "line\nbreak-key"] {
        assert!(parse_save(bearer.clone(), Some(key.into()), None).is_err());
    }
    // An edit keeps the stored key; another endpoint needs it again.
    let previous = ModelConnection {
        endpoint: "http://127.0.0.1:11434/v1".into(),
        credential_id: Some("stored-key".into()),
        ..bearer.clone()
    };
    let (kept, _) = parse_save(bearer.clone(), None, Some(&previous)).unwrap();
    assert_eq!(kept.credential_id.as_deref(), Some("stored-key"));
    let moved = ModelConnection {
        endpoint: "https://example.com/v1".into(),
        ..bearer.clone()
    };
    assert_eq!(
        parse_save(moved.clone(), None, Some(&previous)).unwrap_err(),
        "KEY_CONFIRMATION_REQUIRED"
    );
    assert!(parse_save(moved, Some("private-test-key".into()), Some(&previous)).is_ok());
    // No authentication drops the stored key and any key entered with it.
    let (none, key) =
        parse_save(local(), Some("private-test-key".into()), Some(&previous)).unwrap();
    assert_eq!((none.credential_id, key), (None, None));
}
#[test]
fn a_connection_serves_its_named_models_when_the_agent_may_use_them() {
    let connection = ModelConnection {
        default_model_id: Some("qwen3".into()),
        manual_model_id: Some("custom".into()),
        ..local()
    };
    let models = |c: &ModelConnection| c.members().into_iter().map(|m| m.model).collect::<Vec<_>>();
    assert_eq!(models(&connection), ["qwen3", "custom"]);
    let same = ModelConnection {
        manual_model_id: Some("qwen3".into()),
        ..connection.clone()
    };
    assert_eq!(models(&same), ["qwen3"]);
    let no_context = ModelConnection {
        manual_context_window: None,
        ..connection.clone()
    };
    assert!(models(&no_context).is_empty());
    let unsloth = ModelConnection {
        driver: Driver::Unsloth,
        ..connection
    };
    assert!(models(&unsloth).is_empty());
    let disabled = ModelConnection {
        server_tools_disabled: true,
        ..unsloth
    };
    assert_eq!(models(&disabled), ["qwen3", "custom"]);
}
/// "migrates legacy categories" and "loads a pre-category configuration
/// without changing its route".
#[test]
fn connections_saved_before_drivers_keep_their_model_route_and_key() {
    let id = uuid::Uuid::new_v4().to_string();
    let legacy = serde_json::json!({
        "id": id, "name": "Local", "endpoint": "http://localhost:11434/v1",
        "model": "qwen3", "images": false, "authenticated": true, "generation": "g"
    });
    let connection: ModelConnection = serde_json::from_value(migrate(legacy)).unwrap();
    assert_eq!(
        (connection.driver, connection.source_kind, connection.auth),
        (Driver::Ollama, SourceKind::Local, Auth::Bearer)
    );
    assert_eq!(connection.credential_id.as_deref(), Some(id.as_str()));
    assert_eq!(connection.endpoint, "http://localhost:11434/v1");
    assert_eq!(
        connection.manual_context_window,
        Some(LEGACY_CONTEXT_WINDOW)
    );
    let members = connection.members();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].route(), format!("{id}/qwen3"));
    let remote = serde_json::json!({
        "id": id, "name": "API", "endpoint": "https://example.com/v1",
        "model": "gpt", "authenticated": false, "credential_id": null, "generation": "g"
    });
    let remote: ModelConnection = serde_json::from_value(migrate(remote)).unwrap();
    assert_eq!(
        (
            remote.driver,
            remote.source_kind,
            remote.auth,
            remote.credential_id.clone()
        ),
        (Driver::OpenaiCompatible, SourceKind::Api, Auth::None, None)
    );
    // Stored connections are never migrated again.
    let stored = serde_json::to_value(&remote).unwrap();
    assert_eq!(migrate(stored.clone()), stored);
    assert!(stored.get("model").is_none());
}
