use super::*;

#[test]
fn only_offer_distinct_addressable_displays() {
    let inventory = |ids: &[&str]| Desktop {
        displays: ids.iter().map(|s| s.to_string()).collect(),
        control: false,
    };
    assert!(inventory(&["a", "b"]).valid());
    for invalid in [
        inventory(&[]),
        inventory(&["a", "a"]),
        inventory(&[" "]),
        inventory(&["a"; 65]),
    ] {
        assert!(!invalid.valid());
    }
}

#[test]
fn denied_and_mismatched_owners_never_spawn_a_worker() {
    let owner = Owner {
        account_id: "person".into(),
        device_id: "device".into(),
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut server = sessions();
    for stale in [false, true] {
        let policy: Policy = Arc::new(move |owner| {
            stale.then(|| Grant {
                owner: Owner {
                    device_id: "old-registration".into(),
                    ..owner.clone()
                },
                control: true,
                revision: "1".into(),
            })
        });
        server.receive(
            &owner,
            json!({
                "stream":"a0000000-0000-4000-8000-000000000001","data":{"type":"probe","version":1}
            }),
            &tx,
            &policy,
            Arc::new(|_| panic!("unexpected viewing event")),
        );
        assert_eq!(rx.try_recv().unwrap()["data"]["code"], "disabled");
    }
}

#[test]
fn additional_displays_are_distinct_read_only_and_bound_to_one_connection() {
    let g = Arc::new(Mutex::new(Group::default()));
    let reserve = |id: &str, display: &str, parent, control| {
        Subscription::reserve(g.clone(), id, display, parent, control)
    };
    let main = reserve("main", "one", None, true).unwrap();
    assert!(reserve("second", "two", None, false).is_err());
    assert!(reserve("second", "one", Some("main"), false).is_err());
    assert!(reserve("second", "two", Some("main"), true).is_err());
    assert!(reserve("second", "two", Some("other"), false).is_err());
    let second = reserve("second", "two", Some("main"), false).unwrap();
    assert!(second.current());
    let other = Arc::new(Mutex::new(Group::default()));
    assert!(Subscription::reserve(other.clone(), "new", "other", None, true).is_err());
    drop(main);
    assert!(!second.current());
    assert!(reserve("third", "three", Some("main"), false).is_err());
    drop(second);
    assert!(Subscription::reserve(other, "new", "other", None, true).is_ok());
}

#[tokio::test]
async fn switching_waits_for_the_last_retiring_preview_but_never_queues_for_a_live_seat() {
    let group = Arc::new(Mutex::new(Group::default()));
    let stream = |display: &str, secondary| Subscription {
        group: group.clone(),
        primary: "a".into(),
        display: display.into(),
        secondary,
    };
    let a = stream("a", false);
    let b = stream("b", true);
    let c = stream("c", true);
    {
        let mut state = group.lock().unwrap();
        state.primary = Some(a.primary.clone());
        for sub in [&a, &b, &c] {
            state
                .displays
                .insert(sub.display.clone(), Participant::new(sub.secondary));
        }
    }
    // No waiting for a different active viewer. A normal reservation
    // against the live group still returns busy.
    Subscription::await_handoff(&group).await.unwrap();
    assert!(matches!(
        Subscription::reserve(group.clone(), "d", "d", None, true),
        Err("busy")
    ));
    drop(a);
    assert!(!b.current());
    let waiting = Subscription::await_handoff(&group);
    tokio::pin!(waiting);
    tokio::select! {
        biased;
        result = &mut waiting => panic!("early handoff: {result:?}"),
        _ = std::future::ready(()) => {}
    }
    drop(b);
    tokio::select! {
        biased;
        result = &mut waiting => panic!("one preview is still closing: {result:?}"),
        _ = std::future::ready(()) => {}
    }
    drop(c);
    waiting.await.unwrap();
    assert!(group.lock().unwrap().displays.is_empty());
}
