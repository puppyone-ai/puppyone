use super::*;

#[test]
fn connection_fsm_tracks_multiple_cloud_machines_independently() {
    let mut pool = MachinePool::default();
    assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
    assert_eq!(pool.state("proj-b"), ConnectionState::Cold);

    let gen_a = pool.begin_connect("proj-a");
    assert!(pool.is_connecting("proj-a"));
    assert_eq!(
        pool.state("proj-a"),
        ConnectionState::Connecting { generation: gen_a }
    );
    assert_eq!(pool.state("proj-b"), ConnectionState::Cold);

    let gen_b = pool.begin_connect("proj-b");
    assert!(gen_b > gen_a);
    assert!(pool.is_connecting("proj-a"));
    assert!(pool.is_connecting("proj-b"));

    // Failing proj-b leaves proj-a completely untouched.
    pool.mark_failed("proj-b", "network timeout");
    assert_eq!(
        pool.state("proj-b"),
        ConnectionState::Failed("network timeout".into())
    );
    assert!(pool.is_connecting("proj-a"));

    // Cancelling proj-a returns only proj-a to Cold.
    pool.cancel_connect("proj-a");
    assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
    assert_eq!(
        pool.state("proj-b"),
        ConnectionState::Failed("network timeout".into())
    );
}

#[test]
fn clear_all_drops_every_machine_state_on_sign_out() {
    let mut pool = MachinePool::default();
    pool.begin_connect("proj-a");
    pool.mark_failed("proj-b", "denied");
    pool.clear_all();
    assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
    assert_eq!(pool.state("proj-b"), ConnectionState::Cold);
    assert!(pool.warm_projects().is_empty());
}

#[test]
fn control_plane_and_compute_plane_remain_decoupled_and_upgrade_in_place() {
    let responder: po_client::cloud_access::account::Responder =
        Arc::new(|_| Ok(serde_json::json!({"data": []})));
    let (broker, _browser, _live) =
        po_client::cloud_access::account::responding_live_account_fixture(responder);
    let binding = broker.signed_in_binding().expect("fixture binding");
    let mut pool = MachinePool::default();

    // 1. Chat Plane mounts synchronously at 0ms while Compute stays Cold (Sleeping).
    let cp_target = AgentTarget::control_plane(broker.clone(), binding.clone(), "proj-a".into())
        .expect("control plane target");
    let storage = cp_target.storage.clone();
    let (root_a, created) = pool.register_control_plane(&cp_target);
    assert!(created);
    assert!(pool.has_chat_plane("proj-a"));
    assert!(!pool.is_live("proj-a"));
    assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
    assert!(!pool.has_workbench("proj-a"));

    // 2. Starting compute wake transitions Compute Plane to Connecting without touching Chat Plane.
    let generation = pool.begin_connect("proj-a");
    assert_eq!(
        pool.state("proj-a"),
        ConnectionState::Connecting { generation }
    );
    assert!(pool.has_chat_plane("proj-a"));

    // 3. When Compute Plane wakes, mark_live upgrades the slot in place!
    let live_target = AgentTarget {
        broker,
        binding,
        project: "proj-a".into(),
        workbench: Some("wb-live-99".into()),
        storage,
    };
    let root_b = pool.mark_live(&live_target);
    assert_eq!(root_a, root_b);
    assert!(pool.has_workbench("proj-a"));
    assert!(pool.is_live("proj-a"));
    assert_eq!(pool.state("proj-a"), ConnectionState::Live);

    // 4. Lease loss / idle sleep drops Compute Plane back to Cold & detaches stale
    //    workbench_id while keeping the Chat Plane registered!
    assert!(pool.mark_compute_sleeping("proj-a"));
    assert!(!pool.is_live("proj-a"));
    assert_eq!(pool.state("proj-a"), ConnectionState::Cold);
    assert!(pool.has_chat_plane("proj-a"));
    assert!(!pool.has_workbench("proj-a"));

    // Active Connecting attempt is never clobbered by stale lease eviction.
    pool.begin_connect("proj-a");
    assert!(!pool.mark_compute_sleeping("proj-a"));
    assert!(pool.is_connecting("proj-a"));
}

#[test]
fn file_attempts_join_evict_and_ignore_old_results_per_window() {
    let mut first = MachinePool::default();
    let mut second = MachinePool::default();
    let a = ("a".to_owned(), 1);
    let b = ("b".to_owned(), 2);
    let c = ("c".to_owned(), 3);
    assert!(first.reconcile_attempts(&[a.clone(), b.clone()]));
    assert!(!first.reconcile_attempts(&[b.clone(), a.clone()]));
    assert!(second.reconcile_attempts(std::slice::from_ref(&a)));
    assert!(first.reconcile_attempts(&[b, c]));
    assert!(!first.accepts("a", 1));
    assert!(second.accepts("a", 1));
    assert!(first.accepts("b", 2));
    assert!(first.reconcile_attempts(&[("b".into(), 4)]));
    assert!(!first.accepts("b", 2));
    assert!(first.accepts("b", 4));
    assert!(first.reconcile_attempts(&[]));
    assert_eq!(first.state("b"), ConnectionState::Cold);
    assert!(second.accepts("a", 1));
}
