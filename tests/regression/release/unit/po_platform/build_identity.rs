use super::*;
use core::prelude::v1::test;
use std::path::Path;

#[test]
fn only_an_application_bundle_counts_as_packaged() {
    assert!(bundled(Path::new(
        "/Applications/PuppyOne.app/Contents/MacOS/puppy-one-rust"
    )));
    assert!(!bundled(Path::new(
        "/Users/me/puppy-one-rust/target/release/puppy-one-rust"
    )));
    assert!(!bundled(Path::new(
        "/Users/me/puppy-one-rust/target/debug/PuppyOne Rust Dev.app/Contents/MacOS/puppy-one-rust"
    )));
    assert!(!bundled(Path::new("/x/Contents/MacOS/puppy-one-rust")));
    assert!(!bundled(Path::new("puppy-one-rust")));
}

#[test]
fn channels_and_node_names_follow_the_product() {
    assert_eq!(Channel::parse("stable"), Some(Channel::Stable));
    assert_eq!(Channel::parse("qubits"), None);
    for unsupported in ["beta", "preview", "rc", "archive", "production"] {
        assert_eq!(Channel::parse(unsupported), None, "{unsupported}");
    }
    for channel in [Channel::Dev, Channel::Internal, Channel::Stable] {
        assert_eq!(Channel::parse(channel.key()), Some(channel));
    }
    // A test executable is never bundled; an unstamped build is Dev.
    assert!(!current().packaged);
    if option_env!("PUPPYONE_BUILD_CHANNEL").is_none() {
        assert_eq!(current().channel, Channel::Dev);
    }
    assert!(["darwin", "win32", "linux"].contains(&node_platform()));
    assert!(!node_architecture().is_empty());
    #[cfg(target_os = "macos")]
    assert!(
        system_version()
            .split('.')
            .next()
            .is_some_and(|major| major.parse::<u32>().is_ok())
    );
}

#[test]
fn package_coordinates_follow_the_executable_without_changing_update_policy() {
    let dev = identity_for(BuildCoordinates::default());
    assert_eq!(dev.version, env!("CARGO_PKG_VERSION"));
    let build = identity_for(BuildCoordinates {
        version: Some("0.6.0-internal.77"),
        build_id: Some("77"),
        commit: Some("abc"),
        built_at: Some("2026-12-14T00:00:00Z"),
        source_dirty: true,
    });
    assert_eq!(build.channel, dev.channel);
    assert_eq!(build.version, "0.6.0-internal.77");
    assert_eq!(build.build_id.as_deref(), Some("77"));
    assert_eq!(build.commit.as_deref(), Some("abc"));
    assert_eq!(build.built_at.as_deref(), Some("2026-12-14T00:00:00Z"));
    assert!(build.source_dirty);
}

/// `formatDesktopBuildDiagnostics`: every coordinate on its own line.
#[test]
fn diagnostics_name_every_coordinate() {
    let identity = Identity {
        channel: Channel::Internal,
        version: "0.4.4-internal.7".into(),
        packaged: true,
        build_id: Some("7".into()),
        commit: Some("abc".into()),
        built_at: None,
        source_dirty: false,
    };
    assert_eq!(identity.json()["buildId"], "7");
    assert_eq!(identity.json()["builtAt"], serde_json::Value::Null);
    assert_eq!(
        identity.diagnostics(),
        "PuppyOne GPUI\nChannel: internal\nVersion: 0.4.4-internal.7\nBuild ID: 7\n\
             Commit: abc\nBuilt at: unknown\nSource dirty: false"
    );
}
