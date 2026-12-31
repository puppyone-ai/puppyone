//! Opt-in against a disposable AVD. Never dispatch events to an attached phone.
use super::super::*;
use std::{sync::atomic::AtomicBool, thread, time::Duration};

#[test]
fn android_preview_controls_only_the_requested_test_avd() {
    if std::env::var("PUPPYONE_ADB_TEST_AVD").as_deref() != Ok("PuppyAttachments") {
        return;
    }
    let cancel = AtomicBool::new(false);
    let adb = Bridge::locate().unwrap();
    let items = adb.scan(&cancel).unwrap();
    let mut matches = items.iter().filter(|c| {
        c.transport.binding.is_some()
            && adb
                .shell(
                    c.transport.id,
                    "getprop ro.kernel.qemu\ngetprop ro.boot.qemu.avd_name\n",
                    512,
                    &cancel,
                )
                .unwrap_or_default()
                == b"1\nPuppyAttachments\n"
    });
    let avd = matches
        .next()
        .expect("boot the PuppyAttachments test emulator");
    assert!(matches.next().is_none());
    let key = avd.transport.binding.unwrap();
    let devices = adb.discover(&cancel).unwrap();
    assert_eq!(
        devices.devices.iter().filter(|d| d.binding == key).count(),
        1
    );
    let mut session = Session::open(adb.clone(), key, &cancel).unwrap();
    let first = session.capture(&cancel).unwrap();
    let image = image::load_from_memory(&first).unwrap();
    let dims = (image.width(), image.height());
    assert!(
        session
            .send(Gesture::Tap(dims.0, dims.1), dims, &cancel)
            .is_err()
    );
    assert!(session.send(Gesture::Home, (0, 0), &cancel).is_err());
    session.send(Gesture::Home, dims, &cancel).unwrap();
    thread::sleep(Duration::from_millis(700));
    let home = session.capture(&cancel).unwrap();
    session
        .send(
            Gesture::Swipe {
                start: (dims.0 / 2, dims.1 * 3 / 4),
                end: (dims.0 / 2, dims.1 / 5),
                ms: 300,
            },
            dims,
            &cancel,
        )
        .unwrap();
    thread::sleep(Duration::from_millis(800));
    assert_ne!(
        blake3::hash(&home),
        blake3::hash(&session.capture(&cancel).unwrap())
    );
    session
        .send(Gesture::Tap(dims.0 / 2, dims.1 / 8), dims, &cancel)
        .unwrap();
    session.send(Gesture::Back, dims, &cancel).unwrap();
    session.send(Gesture::Overview, dims, &cancel).unwrap();
    session.send(Gesture::Home, dims, &cancel).unwrap();
    // Sever the real monitor socket without stopping a developer's ADB
    // server. The same transport is still connected, but the old session
    // must never issue another input or resume on its own.
    session
        .monitor
        .0
        .shutdown(std::net::Shutdown::Both)
        .unwrap();
    assert_eq!(
        session.send(Gesture::Home, dims, &cancel),
        Err(Error::Device(Unavailable::Stale))
    );
    assert_eq!(
        session.capture(&cancel),
        Err(Error::Device(Unavailable::Stale))
    );
    drop(session);
    assert!(
        Session::open(adb, key, &cancel)
            .unwrap()
            .capture(&cancel)
            .is_ok()
    );
}

// Feed the forwarded local pairing port, connection port and disposable code
// on stdin. The test's ADB server has a separate home and key store.
#[test]
fn wireless_pair_and_connect_on_isolated_emulator() {
    if std::env::var("PUPPYONE_ADB_TEST_WIFI").as_deref() != Ok("PuppyAttachments") {
        return;
    }
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    let mut parts = line.split_whitespace();
    let mut address = || {
        format!(
            "127.0.0.1:{}",
            parts.next().unwrap().parse::<u16>().unwrap()
        )
    };
    let pair = address();
    let connect = address();
    let cancel = AtomicBool::new(false);
    let mut adb = Bridge::locate().unwrap();
    adb.port = 5897;
    adb.pair(&pair, parts.next().unwrap().to_string(), &cancel)
        .unwrap();
    adb.connect(&connect, &cancel).unwrap();
    for _ in 0..16 {
        thread::sleep(Duration::from_millis(300));
        let rows = adb.scan(&cancel).unwrap();
        if let Some(t) = rows.iter().find(|item| {
            item.transport.link == Link::Wifi
                && item.transport.binding.is_some()
                && adb
                    .shell(
                        item.transport.id,
                        "getprop ro.boot.qemu.avd_name\n",
                        512,
                        &cancel,
                    )
                    .unwrap_or_default()
                    == b"PuppyAttachments\n"
        }) {
            let key = t.transport.binding.unwrap();
            let directory = adb.discover(&cancel).unwrap();
            let device = directory.devices.iter().find(|d| d.binding == key).unwrap();
            assert!(device.wifi && device.usb && !device.ambiguous);
            let capture = adb
                .shell(t.transport.id, "screencap -p\n", 32 * 1024 * 1024, &cancel)
                .unwrap();
            assert!(image::load_from_memory(&capture).is_ok());
            return;
        }
    }
    panic!("wireless transport was not available");
}
