pub(super) fn available() -> bool {
    po_platform::platform::capabilities::Capabilities::probe()
        .host_sharing
        .is_available()
}
