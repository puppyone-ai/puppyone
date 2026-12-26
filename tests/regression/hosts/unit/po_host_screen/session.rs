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
