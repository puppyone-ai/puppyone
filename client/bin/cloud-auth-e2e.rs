//! Feature-gated (`test-support`) CLI driver for cross-repo Desktop sign-in
//! end-to-end tests. Never built into release installers.
#[cfg(feature = "test-support")]
fn main() {
    if let Err(error) = po_client::cloud_access::account::e2e_harness::run_cli() {
        eprintln!("{error}");
        std::process::exit(2);
    }
}
