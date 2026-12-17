use super::*;

#[test]
fn current_os_and_arch_have_stable_keys() {
    let (os, arch) = current();
    assert!(!os.key().is_empty());
    assert!(!arch.key().is_empty());
    assert!(Os::Macos.is_macos());
    assert!(Os::Windows.is_windows());
    assert!(Os::Linux.is_linux());
    assert!(Os::Macos.is_unix_like());
    assert!(Os::Linux.is_unix_like());
    assert!(!Os::Windows.is_unix_like());
    assert_eq!(Os::Macos.key(), "mac");
    assert_eq!(Os::Windows.key(), "win");
    assert_eq!(Os::Linux.key(), "linux");
    assert_eq!(Arch::Arm64.key(), "arm64");
    assert_eq!(Arch::X64.key(), "x64");
}
