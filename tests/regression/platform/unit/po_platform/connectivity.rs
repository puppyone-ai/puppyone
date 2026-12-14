use super::*;
#[test]
fn online_requires_an_active_non_loopback_ip_interface() {
    let active = (libc::IFF_UP | libc::IFF_RUNNING) as u32;
    for family in [libc::AF_INET, libc::AF_INET6] {
        assert!(usable_interface(active, Some(family)));
        assert!(!usable_interface(
            active | libc::IFF_LOOPBACK as u32,
            Some(family)
        ));
        assert!(!usable_interface(libc::IFF_UP as u32, Some(family)));
        assert!(!usable_interface(libc::IFF_RUNNING as u32, Some(family)));
        assert!(!usable_interface(0, Some(family)));
    }
    assert!(!usable_interface(active, None));
    assert!(!usable_interface(active, Some(libc::AF_UNIX)));
}
#[test]
fn real_interface_enumeration_returns_a_known_state_without_network_io() {
    assert!(
        online().is_some(),
        "the local OS interface query must succeed"
    );
}
