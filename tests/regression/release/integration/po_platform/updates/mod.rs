#[path = "configuration_tests.rs"]
mod configuration_tests;
#[path = "transport_tests.rs"]
mod transport_tests;
use super::*;
use core::prelude::v1::test;

fn identity(channel: Channel, packaged: bool) -> Identity {
    Identity {
        channel,
        version: "0.4.4".into(),
        packaged,
        ..crate::platform::build_identity::current()
    }
}

/// `electron.update-service.test.mjs`'s configuration and disabled cases.
#[test]
fn disabled_reasons_follow_the_product_order() {
    let none = |_: &str| None;
    let dev = configuration(&identity(Channel::Dev, false), none);
    assert_eq!(
        disabled_reason(&dev, false, || Signature::Release).as_deref(),
        Some("Auto updates are disabled for Development builds.")
    );
    let unpackaged = configuration(&identity(Channel::Stable, false), none);
    assert!(
        disabled_reason(&unpackaged, false, || Signature::Release)
            .unwrap()
            .contains("outside a packaged release build")
    );
    let packaged = configuration(&identity(Channel::Stable, true), none);
    #[cfg(target_os = "macos")]
    assert!(
        disabled_reason(&packaged, true, || Signature::AdHoc)
            .unwrap()
            .contains("ad-hoc signed")
    );
    if option_env!("PUPPYONE_UPDATE_FEED_URL").is_none() {
        assert!(
            disabled_reason(&packaged, true, || Signature::Release)
                .unwrap()
                .contains("names no update feed")
        );
    }
}

#[test]
fn a_development_build_may_use_a_local_feed_only_when_forced() {
    let env = |forced: bool| {
        move |key: &str| match key {
            "PUPPYONE_DESKTOP_DEV_UPDATE_URL" => Some("http://127.0.0.1:8765/feed/".into()),
            "PUPPYONE_DESKTOP_FORCE_DEV_UPDATE_CONFIG" => forced.then(|| "1".into()),
            _ => None,
        }
    };
    let off = configuration(&identity(Channel::Dev, false), env(false));
    assert_eq!((off.feed, off.force_dev), (None, false));
    let on = configuration(&identity(Channel::Dev, false), env(true));
    assert!(on.force_dev);
    assert_eq!(on.update_channel, Some("dev"));
    assert_eq!(on.feed.unwrap().as_str(), "http://127.0.0.1:8765/feed");
    assert_eq!(
        disabled_reason(
            &configuration(&identity(Channel::Dev, false), env(true)),
            false,
            || unreachable!()
        ),
        None
    );
    // A packaged build never takes the override.
    let packaged = configuration(&identity(Channel::Dev, true), env(true));
    assert!(!packaged.force_dev);
}

#[test]
fn codesign_output_tells_release_from_ad_hoc() {
    let signed = |text: &str| signature_of(Ok((true, text.into())));
    assert_eq!(
        signed("Authority=Developer ID Application: PuppyOne (TEAM)\nAuthority=Apple Root CA"),
        Signature::Release
    );
    assert_eq!(signed("Signature=adhoc"), Signature::AdHoc);
    assert_eq!(
        signed("Authority=Apple Development: me"),
        Signature::OtherCertificate
    );
    assert_eq!(
        signature_of(Ok((false, String::new()))),
        Signature::Unsigned
    );
}

#[test]
fn the_download_preference_defaults_on_and_persists() {
    let dir = tempfile::tempdir().unwrap();
    assert!(read_automatic_download(dir.path()));
    write_automatic_download(dir.path(), false).unwrap();
    assert!(!read_automatic_download(dir.path()));
}
