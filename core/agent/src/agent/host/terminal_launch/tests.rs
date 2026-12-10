use super::*;
use crate::agent::application::tests_support::run_local;
use crate::agent::tooling::installation::executable_resolver::{ResolutionContext, SearchContext};
use core::prelude::v1::test;
fn context(signal: CancelSignal) -> ResolutionContext {
    ResolutionContext {
        environment: [("PATH".into(), "/version-two:/usr/bin:/bin".into())].into(),
        environment_source: "fixture".into(),
        environment_complete: true,
        environment_reason_code: None,
        executable_search: SearchContext::default(),
        signal: Some(signal),
    }
}
fn candidate(id: &str) -> ResolvedCandidate {
    ResolvedCandidate {
        executable_path: format!("/tools/{id}"),
        args_prefix: if id == "cursor" {
            vec!["agent".into()]
        } else {
            vec![]
        },
        launch_path_entry: "/tools".into(),
        ..Default::default()
    }
}
fn resolver(resolve: Resolve, verify: Verify) -> TerminalLaunchResolver {
    TerminalLaunchResolver::new(
        DEFAULT_LOCAL_AGENT_INSTALLATION_REGISTRY.clone(),
        Rc::new(|signal| Box::pin(async move { Ok(context(signal)) })),
        resolve,
        verify,
    )
}
fn trusted() -> Resolve {
    Rc::new(|definition, _| {
        Box::pin(async move {
            Ok(Observation::Found {
                candidate: Box::new(candidate(&definition.id)),
                reason_code: None,
            })
        })
    })
}
#[test]
fn missing_failed_or_replaced_installations_cannot_be_launched_from_cached_visibility() {
    run_local(async {
        for status in ["missing", "failed", "error"] {
            let resolver = resolver(
                Rc::new(move |_, _| {
                    Box::pin(async move {
                        match status {
                            "missing" => Ok(Observation::NotFound {
                                reason_code: "not-found".into(),
                            }),
                            "failed" => Ok(Observation::Failed {
                                reason_code: "permission-denied".into(),
                            }),
                            _ => Err(AgentError::new("private filesystem error")),
                        }
                    })
                }),
                Rc::new(|_| panic!("unavailable candidates cannot reach verification")),
            );
            assert_eq!(
                resolver
                    .resolve("codex", CancelSignal::default())
                    .await
                    .unwrap_err()
                    .message,
                "TERMINAL_AGENT_UNAVAILABLE"
            );
        }
        let resolver = resolver(
            trusted(),
            Rc::new(|_| Box::pin(async { Err(AgentError::new("identity changed")) })),
        );
        assert_eq!(
            resolver
                .resolve("codex", CancelSignal::default())
                .await
                .unwrap_err()
                .message,
            "TERMINAL_AGENT_UNAVAILABLE"
        );
    });
}
