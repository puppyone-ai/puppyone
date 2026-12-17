use super::*;

/// The real login shell and installation on this machine.
#[test]
fn live_codex_discovery_reads_the_login_shell() {
    use super::super::codex_discovery::{CodexDiscoveryOptions, discover_codex_executable};
    run_local(async {
        let readiness = discover_codex_executable(CodexDiscoveryOptions::default(), None)
            .await
            .unwrap();
        let mut shown = readiness.clone();
        crate::agent::contract::js::delete(&mut shown, "environment");
        eprintln!("{shown:#}");
        assert!(readiness["status"].is_string());
    });
}

/// Discovery, launch and inspection of the real app-server (no turn).
#[test]
fn live_codex_app_server_inspection() {
    use super::super::codex_discovery::{CodexDiscoveryOptions, discover_codex_executable};
    run_local(async {
        let readiness = discover_codex_executable(CodexDiscoveryOptions::default(), None)
            .await
            .unwrap();
        assert_eq!(readiness["status"], "ready", "{readiness}");
        let exits: Events = Rc::default();
        let sink = exits.clone();
        let adapter = CodexAppServerAdapter::new(CodexAdapterOptions {
            executable_path: readiness["executablePath"].as_str().unwrap().into(),
            environment: Some(readiness["environment"].clone()),
            workspace_root: std::env::temp_dir().to_string_lossy().into_owned(),
            app_version: "test".into(),
            spawner: None,
            connection_factory: None,
            on_event: Rc::new(|_| {}),
            on_exit: Rc::new(move |info| sink.borrow_mut().push(info)),
            on_session_persisted: None,
            standby: None,
            fast_model_list_timeout_ms: None,
        });
        let inspection = adapter.inspect().await.unwrap();
        crate::agent::runtime::agent_runtime_port::assert_agent_runtime_inspection(
            &adapter,
            &inspection,
            "codex",
        )
        .unwrap();
        eprintln!(
            "account type={} models={}",
            inspection
                .account
                .as_ref()
                .map_or(&Value::Null, |a| &a["account"]["type"]),
            inspection.models.as_ref().map_or(0, Vec::len)
        );
        adapter.dispose().await.unwrap();
        assert_eq!(exits.borrow().len(), 1);
        assert_eq!(exits.borrow()[0]["expected"], true);
    });
}
