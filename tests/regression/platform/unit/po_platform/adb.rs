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

#[test]
fn discovery_recognizes_usb_mdns_and_network_and_rejects_missing_transport_ids() {
    let (usb, name) =
        bridge::parse("X123 device usb:2-1 product:x model:Pixel_Tablet transport_id:17").unwrap();
    assert_eq!(usb.link, Link::Usb);
    assert_eq!(name, "Pixel Tablet");
    assert_eq!(
        bridge::parse("adb-key._adb-tls-connect._tcp device transport_id:7")
            .unwrap()
            .0
            .link,
        Link::Wifi
    );
    let wait = bridge::parse("192.168.1.2:35005 unauthorized transport_id:8")
        .unwrap()
        .0;
    assert_eq!(wait.link, Link::Wifi);
    assert_eq!(wait.state, State::Unauthorized);
    for line in [
        "List of devices attached",
        "X123 device",
        "X123 device transport_id:0",
    ] {
        assert!(bridge::parse(line).is_none());
    }
}

#[test]
fn pairing_addresses_identity_and_input_have_closed_formats() {
    for invalid in [
        "--help",
        "192.168.1.9",
        "host:5353",
        "0.0.0.0:5",
        "127.0.0.1:0",
        "10.0.0.2:5555; echo",
    ] {
        assert!(bridge::endpoint(invalid).is_err());
    }
    assert!(bridge::endpoint("10.0.0.2:45678").is_ok());
    assert!(bridge::endpoint("[::1]:45678").is_ok());
    let read = |serial: &str, android: &str| {
        bridge::Identity::read(&format!("{serial}\n{android}\ntablet\n"))
    };
    let android = "1234567890abcdef";
    let (key, tablet) = read("A", android).unwrap();
    assert!(tablet);
    assert_ne!(key.binding(), read("B", android).unwrap().0.binding());
    assert_ne!(
        key.binding(),
        read("A", "1234567890abcd00").unwrap().0.binding()
    );
    for serial in ["", "$HOME", "X'; exit #", "abc def"] {
        assert!(read(serial, android).is_none())
    }
    assert!(read("A", "null").is_none());
    assert!(Gesture::Tap(30, 50).command((30, 100)).is_err());
    assert_eq!(
        Gesture::Swipe {
            start: (1, 2),
            end: (3, 4),
            ms: 5000
        }
        .command((50, 60))
        .unwrap(),
        "input swipe 1 2 3 4 1500"
    );
    assert!(session::png_size(b"bad").is_none());
}
