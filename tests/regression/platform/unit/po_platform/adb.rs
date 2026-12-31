use super::*;

fn ready(binding: Uuid, id: u64, link: Link) -> Transport {
    Transport {
        binding: Some(binding),
        id: NonZeroU64::new(id).unwrap(),
        link,
        state: State::Ready,
    }
}

#[test]
fn new_sessions_prefer_ready_usb_and_isolate_other_bindings() {
    let (a, b, epoch) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let wifi = ready(a, 3, Link::Wifi);
    let usb = ready(a, 5, Link::Usb);
    let other = ready(b, 2, Link::Usb);
    for transports in [[other, wifi, usb], [usb, other, wifi]] {
        let now = Inventory {
            epoch,
            transports: &transports,
        };
        assert_eq!(now.select(a).unwrap().validate(&now), Ok(usb.id));
        assert_eq!(now.select(b).unwrap().validate(&now), Ok(other.id));
    }
    let now = Inventory {
        epoch,
        transports: &[
            Transport {
                state: State::Offline,
                ..usb
            },
            wifi,
            other,
        ],
    };
    assert_eq!(now.select(a).unwrap().validate(&now), Ok(wifi.id));
    assert_eq!(now.select(Uuid::nil()), Err(Unavailable::Unbound));
    assert_eq!(now.select(Uuid::new_v4()), Err(Unavailable::Offline));
}

#[test]
fn active_sessions_never_change_transport_or_survive_monitor_restart() {
    let (a, epoch) = (Uuid::new_v4(), Uuid::new_v4());
    let wifi = ready(a, 3, Link::Wifi);
    let usb = ready(a, 5, Link::Usb);
    let now = Inventory {
        epoch,
        transports: &[wifi, usb],
    };
    let target = now.select(a).unwrap();
    let remaining = Inventory {
        epoch,
        transports: &[wifi],
    };
    assert_eq!(target.validate(&remaining), Err(Unavailable::Stale));
    let wireless = remaining.select(a).unwrap();
    assert_eq!(wireless.validate(&now), Ok(wifi.id));
    for replacement in [
        Transport {
            binding: None,
            ..usb
        },
        ready(Uuid::new_v4(), 5, Link::Usb),
        ready(a, 5, Link::Wifi),
    ] {
        let changed = Inventory {
            epoch,
            transports: &[replacement],
        };
        assert_eq!(target.validate(&changed), Err(Unavailable::Stale));
    }
    let restarted = Inventory {
        epoch: Uuid::new_v4(),
        ..now
    };
    assert_eq!(target.validate(&restarted), Err(Unavailable::Stale));
}

#[test]
fn duplicate_ids_ambiguous_links_and_revocation_fail_closed() {
    let (a, epoch) = (Uuid::new_v4(), Uuid::new_v4());
    let usb = ready(a, 5, Link::Usb);
    let now = Inventory {
        epoch,
        transports: &[usb],
    };
    let target = now.select(a).unwrap();
    for second in [
        ready(a, 6, Link::Usb),
        ready(Uuid::new_v4(), 5, Link::Wifi),
        Transport {
            binding: None,
            ..usb
        },
    ] {
        let conflict = Inventory {
            epoch,
            transports: &[usb, second],
        };
        assert_eq!(conflict.select(a), Err(Unavailable::Ambiguous));
    }
    for (state, reason) in [
        (State::Unauthorized, Unavailable::Unauthorized),
        (State::Offline, Unavailable::Offline),
    ] {
        let changed = Inventory {
            epoch,
            transports: &[Transport { state, ..usb }],
        };
        assert_eq!(target.validate(&changed), Err(reason));
        assert_eq!(changed.select(a), Err(reason));
    }
}
