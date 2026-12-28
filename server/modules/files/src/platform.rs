pub(super) fn available() -> bool {
    po_platform::platform::capabilities::Capabilities::probe()
        .computer_sharing
        .is_available()
}
