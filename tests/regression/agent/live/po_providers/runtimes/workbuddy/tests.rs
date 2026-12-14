use super::*;

/// A conversation started from another computer runs WorkBuddy inside
/// the folder sandbox; WorkBuddy needs its own state directory there.
#[test]
fn live_workbuddy_starts_inside_the_folder_sandbox() {
    use crate::agent::runtimes::workbuddy::workbuddy_identity::WORKBUDDY_INTERNATIONAL_RUNTIME_DESCRIPTOR;
    use crate::agent::transports::jsonl_rpc_connection::sandboxed_agent_spawner;
    use crate::agent::transports::rpc_connection::jsonl_rpc_connection_factory_with_spawner;
    run_local(async {
        let mut checked = 0;
        for (channel, descriptor) in [
            (
                WORKBUDDY_CHINA_CHANNEL,
                WORKBUDDY_CHINA_RUNTIME_DESCRIPTOR.clone(),
            ),
            (
                WORKBUDDY_INTERNATIONAL_CHANNEL,
                WORKBUDDY_INTERNATIONAL_RUNTIME_DESCRIPTOR.clone(),
            ),
        ] {
            let readiness =
                discover_work_buddy_executable(channel, WorkBuddyDiscoveryOptions::default(), None)
                    .await
                    .unwrap();
            if readiness["status"] != "ready" {
                continue;
            }
            let folder = tempfile::tempdir().unwrap();
            let root = crate::platform::paths::canonical_user_path(folder.path()).unwrap();
            let mut options =
                AcpAdapterOptions::new(readiness, &root.to_string_lossy(), descriptor);
            options.app_version = "test".into();
            let spawner = sandboxed_agent_spawner("workbuddy", root).unwrap();
            options.connection_factory = Some(jsonl_rpc_connection_factory_with_spawner(spawner));
            options.standby = None;
            let adapter = work_buddy_acp_adapter(channel, options).unwrap();
            let inspection = adapter.inspect().await;
            adapter.dispose().await.unwrap();
            let inspection = crate::agent::runtime::adapter_commands::AdapterCommand::to_value(
                &inspection.unwrap_or_else(|error| panic!("{} sandboxed: {error}", channel.id)),
            );
            assert!(
                inspection["models"]
                    .as_array()
                    .is_some_and(|m| !m.is_empty()),
                "{inspection}"
            );
            checked += 1;
        }
        assert!(checked > 0, "WorkBuddy is not installed on this computer");
    });
}

#[test]
fn live_workbuddy_china_discovery_and_acp_inspection() {
    run_local(async {
        let readiness = discover_work_buddy_executable(
            WORKBUDDY_CHINA_CHANNEL,
            WorkBuddyDiscoveryOptions::default(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(readiness["status"], "ready", "{readiness}");
        let mut options = AcpAdapterOptions::new(
            readiness,
            &std::env::temp_dir().to_string_lossy(),
            WORKBUDDY_CHINA_RUNTIME_DESCRIPTOR.clone(),
        );
        options.app_version = "test".into();
        let adapter = work_buddy_acp_adapter(WORKBUDDY_CHINA_CHANNEL, options).unwrap();
        let inspection = adapter.inspect().await.unwrap();
        crate::agent::runtime::agent_runtime_port::assert_agent_runtime_inspection(
            &adapter,
            &inspection,
            "workbuddy-china",
        )
        .unwrap();
        eprintln!(
            "workbuddy-china account={:?} models={}",
            inspection.account.as_ref().map(|a| &a["status"]),
            inspection.models.as_ref().map_or(0, Vec::len)
        );
        adapter.dispose().await.unwrap();
    });
}
