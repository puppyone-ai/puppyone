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
    assert_eq!(result.observations.len(), 8);
    assert_eq!(
        result.observations[0],
        Observation::new("claude", ObservationStatus::Found)
    );
    assert_eq!(
        result.observations[1],
        Observation {
            id: "codex".into(),
            status: ObservationStatus::Failed,
            failure: Some(ObservationFailure::Product)
        }
    );
    assert!(
        result.observations[2..]
            .iter()
            .all(|o| o.status == ObservationStatus::NotFound && o.failure.is_none())
    );
    assert!(
        !result
            .observations
            .iter()
            .any(|o| o.id == BUILT_IN_AGENT_ID)
    );
}
