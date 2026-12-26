use super::*;
use crate::cloud_access::account as auth;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn concurrent_callers_share_one_leader_and_receive_ready_id() {
    let responder: auth::Responder = Arc::new(|_| Ok(serde_json::json!({})));
    let (broker, _browser, _live) = auth::responding_live_account_fixture(responder);
    let binding = broker.signed_in_binding().expect("binding");
    let project = format!("sf-shared-{}", uuid::Uuid::new_v4());
    let leader_count = Arc::new(AtomicUsize::new(0));
    let joined_count = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(std::sync::Barrier::new(4));

    let mut handles = Vec::new();
    for _ in 0..4 {
        let binding = binding.clone();
        let project = project.clone();
        let leader_count = leader_count.clone();
        let joined_count = joined_count.clone();
        let barrier = barrier.clone();
        handles.push(std::thread::spawn(move || {
            let cancel = Cancellation::default();
            barrier.wait();
            match acquire(&binding, &project, &cancel).unwrap() {
                WakeSlot::Leader(guard) => {
                    leader_count.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(60));
                    guard.finish_ready("wb-single-flight".into());
                    "wb-single-flight".to_owned()
                }
                WakeSlot::JoinedReady { id } => {
                    joined_count.fetch_add(1, Ordering::SeqCst);
                    id
                }
            }
        }));
    }

    for h in handles {
        assert_eq!(h.join().unwrap(), "wb-single-flight");
    }
    assert_eq!(leader_count.load(Ordering::SeqCst), 1);
    assert_eq!(joined_count.load(Ordering::SeqCst), 3);
}

#[test]
fn cancelling_a_follower_unblocks_immediately_without_affecting_leader() {
    let responder: auth::Responder = Arc::new(|_| Ok(serde_json::json!({})));
    let (broker, _browser, _live) = auth::responding_live_account_fixture(responder);
    let binding = broker.signed_in_binding().expect("binding");
    let project = format!("sf-cancel-{}", uuid::Uuid::new_v4());

    let leader_cancel = Cancellation::default();
    let WakeSlot::Leader(guard) = acquire(&binding, &project, &leader_cancel).unwrap() else {
        panic!("first caller must be leader");
    };

    let follower_cancel = Cancellation::default();
    let follower_cancel_trigger = follower_cancel.clone();
    let b2 = binding.clone();
    let p2 = project.clone();
    let follower = std::thread::spawn(move || acquire(&b2, &p2, &follower_cancel));
    std::thread::sleep(Duration::from_millis(30));
    follower_cancel_trigger.cancel();
    let res = follower.join().unwrap();
    assert!(matches!(res, Err(AuthError::Cancelled)));

    guard.finish_ready("wb-still-good".into());
}

#[test]
fn dropped_leader_cleanly_elects_follower_without_deadlock() {
    let responder: auth::Responder = Arc::new(|_| Ok(serde_json::json!({})));
    let (broker, _browser, _live) = auth::responding_live_account_fixture(responder);
    let binding = broker.signed_in_binding().expect("binding");
    let project = format!("sf-drop-{}", uuid::Uuid::new_v4());

    let cancel = Cancellation::default();
    let WakeSlot::Leader(guard) = acquire(&binding, &project, &cancel).unwrap() else {
        panic!("first caller must be leader");
    };

    let b2 = binding.clone();
    let p2 = project.clone();
    let follower = std::thread::spawn(move || {
        let c = Cancellation::default();
        match acquire(&b2, &p2, &c).unwrap() {
            WakeSlot::Leader(g2) => {
                g2.finish_ready("wb-re-elected".into());
                true
            }
            WakeSlot::JoinedReady { .. } => false,
        }
    });
    std::thread::sleep(Duration::from_millis(30));
    // Leader drops without calling finish_ready (simulates cancel/failure).
    drop(guard);
    assert!(
        follower.join().unwrap(),
        "follower must be elected as new leader"
    );
}
