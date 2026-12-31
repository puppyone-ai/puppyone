//! Production registry over harmless temporary CLI files.
use crate::agent::application::tests_support::run_local;
use crate::agent::bootstrap::registry_factory::{RuntimeRegistryOptions, create_default_registry};
use crate::agent::domain::agent_error::AgentResult;
use crate::agent::runtime::agent_runtime_registry::RuntimeDiscovery;
use crate::agent::runtime::tasks::CancelSignal;
use futures_util::future::LocalBoxFuture;
use serde_json::{Value, json};
use std::rc::Rc;

struct UnexpectedProbe;

impl RuntimeDiscovery for UnexpectedProbe {
    fn discover(
        &self,
        _refresh: bool,
        _signal: CancelSignal,
    ) -> LocalBoxFuture<'static, AgentResult<Value>> {
        panic!("an installation summary invoked native discovery");
    }
}

#[test]
fn installation_summaries_map_real_cli_recipes_without_checking_accounts() {
    use crate::agent::application::processes::agent_process_supervisor::AgentProcessSupervisor;
    use crate::agent::application::runtime_resolution::runtime_resolution_coordinator::RuntimeResolutionCoordinator;
    use crate::agent::tooling::discovery::command_environment::{
        CachedCommandEnvironment, EnvMap, EnvironmentSnapshot,
    };
    use std::cell::Cell;

    run_local(async {
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path();
        for name in ["cursor-agent", "opencode"] {
            let mut file = bin.join(name);
            if cfg!(windows) {
                file.set_extension("cmd");
            }
            std::fs::write(&file, "fixture without a runnable version command").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let path = bin.to_string_lossy().into_owned();
        let reads = Rc::new(Cell::new(0));
        let count = reads.clone();
        let env = CachedCommandEnvironment::new(
            Some(Rc::new(move |_, _, _, _| {
                count.set(count.get() + 1);
                let environment = EnvMap::from([
                    ("PATH".into(), path.clone()),
                    ("PATHEXT".into(), ".CMD;.EXE".into()),
                ]);
                Box::pin(async move {
                    Ok(EnvironmentSnapshot {
                        environment,
                        complete: true,
                        source: "fixture".into(),
                        reason_code: None,
                    })
                })
            })),
            None,
            None,
        );
        super::install();
        let mut options = RuntimeRegistryOptions {
            command_environment: Some(env),
            ..Default::default()
        };
        for recipe in crate::agent::contract::provider_catalog::local_chat_recipes() {
            options = options.with_discovery(&recipe.runtime_id, Rc::new(UnexpectedProbe));
        }
        let host = create_default_registry(options).unwrap();
        let resolver = RuntimeResolutionCoordinator::new(
            host.clone(),
            AgentProcessSupervisor::new(None),
            None,
        );
        for refresh in [false, false, true] {
            let result = resolver
                .query_catalog(&json!({"refresh":refresh}), None)
                .await
                .unwrap();
            let rows = result["runtimes"].as_array().unwrap();
            for id in ["cursor", "opencode-native", "puppyone-agent"] {
                let row = rows
                    .iter()
                    .find(|row| row["descriptor"]["id"] == id)
                    .unwrap();
                let status = &row["readiness"];
                assert_eq!(status["status"], "detected", "{id}: {status}");
                assert_eq!(status["selectable"], false);
                assert!(status["executablePath"].is_null());
                assert!(status["environment"].is_null());
            }
            assert!(result["selectedRuntimeId"].is_null());
            assert!(result["account"].is_null());
            assert_eq!(reads.get(), if refresh { 2 } else { 1 });
        }
        host.dispose().await.unwrap();
    });
}
