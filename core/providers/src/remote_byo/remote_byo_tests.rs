/// Installing the products also gives the client its Personal BYO driver,
/// so a client that links no engine can still run the CLIs on a cloud
/// computer without a Host.
#[test]
fn installing_the_products_installs_the_personal_byo_driver() {
    crate::install();
    assert!(crate::workspace::cloud::remote_byo::driver().is_ok());
}
