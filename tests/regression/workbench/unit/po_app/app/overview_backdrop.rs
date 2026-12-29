use super::{ASPECT, LINUX, MAC, MAX_BYTES, MAX_PX, PHONE, PHONE_SCREEN, WINDOWS, assign};

#[test]
fn a_computer_gets_a_photograph_of_its_system_and_keeps_it() {
    let list = [
        (Some("darwin"), "local"),
        (Some("linux"), "project-1"),
        (Some("win32"), "remote-1"),
        (Some("linux"), "project-2"),
        (Some("macos"), "remote-2"),
        (Some("linux"), "project-3"),
        (Some("plan9"), "remote-3"),
        (None, "remote-4"),
    ];
    let given = assign(&list);
    for (i, own) in [(0, MAC), (1, LINUX), (2, WINDOWS), (3, LINUX), (4, MAC), (5, LINUX)] {
        assert!(own.contains(&given[i].unwrap()), "{:?}", list[i]);
    }
    assert_eq!(&given[6..], [None, None]);
    // Nobody shares one while another is free.
    assert_ne!(given[0], given[4]);
    let linux: std::collections::HashSet<_> = [given[1], given[3], given[5]].into();
    assert_eq!(linux.len(), 3);
    // Another order in the list changes nothing.
    let mut turned = list;
    turned.reverse();
    let mut again = assign(&turned);
    again.reverse();
    assert_eq!(again, given);
}

#[test]
fn every_photograph_is_shipped_and_has_the_size_it_is_drawn_at() {
    for path in MAC.iter().chain(WINDOWS).chain(LINUX).chain([&PHONE]) {
        let bytes = crate::assets::embedded(path).unwrap_or_else(|| panic!("{path}"));
        assert!(bytes.len() as u64 <= MAX_BYTES, "{path}");
        let picture = image::load_from_memory(bytes).unwrap();
        let (w, h) = (picture.width(), picture.height());
        assert!(w.max(h) <= MAX_PX, "{path}");
        if *path == PHONE {
            assert_eq!((w, h), PHONE_SCREEN);
        } else {
            assert!((w as f32 / h as f32 - ASPECT).abs() < 0.01, "{path}");
        }
    }
}
