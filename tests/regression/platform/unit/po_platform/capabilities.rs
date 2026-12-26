use super::*;

#[test]
fn capability_matrix_distinguishes_platforms() {
    let mac = Capabilities::for_os(Os::Macos);
    assert!(mac.embedded_web.is_available());
    assert!(mac.office_conversion.is_available());
    assert!(mac.quick_look_thumbnails.is_available());

    let win = Capabilities::for_os(Os::Windows);
    assert!(win.embedded_web.is_available());
    assert!(win.drag_out.is_available());
    assert!(win.native_image_codec.is_available());
    assert!(win.quick_look_thumbnails.is_available());
    assert!(!win.office_conversion.is_available());
    assert!(!win.local_vm_desktop.is_available());

    let linux = Capabilities::for_os(Os::Linux);
    assert!(!linux.embedded_web.is_available());
    assert!(linux.file_open.is_available());
    assert!(!linux.office_conversion.is_available());

    for caps in [mac, win, linux] {
        assert!(caps.computer_sharing.is_available());
    }
    assert!(!Capabilities::for_os(Os::Other).computer_sharing.is_available());
    assert_eq!(Capabilities::probe().os, Os::current());
}
