use super::*;
use core::prelude::v1::test;

#[test]
fn channel_policies_match_product_contracts() {
    assert_eq!(
        channel_policy(Channel::Stable).application_id,
        "ai.puppyone.desktop"
    );
    assert_eq!(channel_policy(Channel::Stable).application_name, "PuppyOne");
    assert!(channel_policy(Channel::Stable).published);
    assert_eq!(
        channel_policy(Channel::Internal).application_id,
        "ai.puppyone.desktop.internal"
    );
    assert_eq!(
        channel_policy(Channel::Internal).application_name,
        "PuppyOne Internal"
    );
    assert!(channel_policy(Channel::Internal).published);
    assert_eq!(
        channel_policy(Channel::Dev).application_id,
        "ai.puppyone.desktop.gpui.dev"
    );
    assert_eq!(
        channel_policy(Channel::Dev).application_name,
        "PuppyOne Rust Dev"
    );
    assert!(!channel_policy(Channel::Dev).published);
}

#[test]
fn application_names_distinguish_channels_worktrees_and_isolated_data() {
    let main_exe =
        Path::new("/Users/me/project/puppyone-rust/puppy-one-rust/target/debug/puppy-one-rust");
    let wt_exe = Path::new(
        "/Users/me/project/puppyone-rust-cloud-desktop/puppy-one-rust/target/debug/puppy-one-rust",
    );
    let e2e_data = Path::new("/Users/me/Library/Application Support/PuppyOne GPUI E2E");
    let tmp_data = Path::new("/var/folders/xx/.tmpAbCd12");

    assert_eq!(
        resolve_application_name(Channel::Stable, Some(wt_exe), Some(e2e_data)),
        "PuppyOne"
    );
    assert_eq!(
        resolve_application_name(Channel::Internal, Some(wt_exe), None),
        "PuppyOne Internal"
    );
    assert_eq!(
        resolve_application_name(Channel::Dev, Some(main_exe), None),
        "PuppyOne Rust Dev"
    );
    assert_eq!(
        resolve_application_name(Channel::Dev, Some(main_exe), Some(tmp_data)),
        "PuppyOne Rust Dev"
    );
    assert_eq!(
        resolve_application_name(Channel::Dev, Some(wt_exe), None),
        "PuppyOne Rust Dev [cloud-desktop]"
    );
    assert_eq!(
        resolve_application_name(Channel::Dev, Some(wt_exe), Some(e2e_data)),
        "PuppyOne Rust Dev [cloud-desktop - E2E]"
    );
    assert_eq!(
        dev_wrapper_bundle_id("PuppyOne Rust Dev [cloud-desktop]"),
        "local.puppyone.gpui.puppyone-rust-dev--cloud-desktop"
    );
}
