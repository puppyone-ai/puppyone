#![allow(dead_code, unused_imports)]
use crate::agent::tooling::connections::legacy_local_agent_inventory::*;
use crate::platform::local_agent_setup::{Observation, ObservationFailure, ObservationStatus};
use std::path::PathBuf;
#[test]
fn installation_inventory_keeps_failed_probes_distinct_from_absence() {
    crate::install();
    let result = discover_from(|agent| match agent.id {
        "claude" => Ok(Some(PathBuf::from("/fixture/claude"))),
        "codex" => Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
        _ => Ok(None),
    });
    assert_eq!(
        result
            .installations
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>(),
        vec!["claude", BUILT_IN_AGENT_ID]
    );
    assert_eq!(result.observations.len(), local_agents().len());
    for (agent, observation) in local_agents().iter().zip(&result.observations) {
        let expected = match agent.id {
            "claude" => Observation::new("claude", ObservationStatus::Found),
            "codex" => Observation {
                id: "codex".into(),
                status: ObservationStatus::Failed,
                failure: Some(ObservationFailure::Product),
            },
            id => Observation::new(id, ObservationStatus::NotFound),
        };
        assert_eq!(observation, &expected);
    }
    assert!(
        !result
            .observations
            .iter()
            .any(|o| o.id == BUILT_IN_AGENT_ID)
    );
}
