use super::*;
use core::prelude::v1::test;

const ID: &str = "0d3b7a4e-1f2a-4b5c-8d9e-0123456789ab";
const RELEASE: &str = "11111111-2222-4333-8444-555555555555";

#[test]
fn store_and_app_links_name_a_template() {
    let store = parse(
        &format!("https://www.puppyone.ai/t/{ID}?release={RELEASE}"),
        STORE_ORIGIN,
        Channel::Stable,
    )
    .unwrap();
    assert_eq!(store.id, ID);
    assert_eq!(store.release.as_deref(), Some(RELEASE));
    assert_eq!(
        share_link(&store, STORE_ORIGIN),
        format!("https://www.puppyone.ai/t/{ID}?release={RELEASE}")
    );
    let app = parse(
        &format!("puppyone-development://templates/import?id={ID}"),
        STORE_ORIGIN,
        Channel::Dev,
    )
    .unwrap();
    assert_eq!((app.id.as_str(), app.release), (ID, None));
    // Another channel's link, another site, extra parts.
    for bad in [
        format!("puppyone://templates/import?id={ID}"),
        format!("https://github.com/t/{ID}"),
        format!("https://www.puppyone.ai/t/{ID}?x=1"),
        format!("https://www.puppyone.ai/t/{ID}#top"),
        format!("https://user@www.puppyone.ai/t/{ID}"),
        format!("https://www.puppyone.ai/t/{ID}?release={RELEASE}&release={RELEASE}"),
        "https://www.puppyone.ai/t/not-a-template".into(),
    ] {
        assert!(parse(&bad, STORE_ORIGIN, Channel::Dev).is_err(), "{bad}");
    }
    // The current channel's app link, and the official store's pages.
    assert_eq!(
        parse(
            &format!("puppyone://templates/import?id={ID}"),
            STORE_ORIGIN,
            Channel::Stable
        ),
        Ok(TemplateRef {
            id: ID.into(),
            release: None
        })
    );
    for bad in [
        format!("https://evil.example/t/{ID}"),
        "https://github.com/user/repo".into(),
        format!("puppyone-development://templates/import?id={ID}"),
        format!("https://www.puppyone.ai/t/{ID}#code"),
    ] {
        assert!(parse(&bad, STORE_ORIGIN, Channel::Stable).is_err(), "{bad}");
    }
    // A packaged app ignores a store override; a development build
    // takes only a loopback one.
    assert_eq!(origin_for(Some("https://evil.example"), true), STORE_ORIGIN);
    assert_eq!(
        origin_for(Some("https://evil.example"), false),
        STORE_ORIGIN
    );
    assert_eq!(
        origin_for(Some("http://localhost:3000/"), true),
        STORE_ORIGIN
    );
    assert_eq!(
        origin_for(Some("http://localhost:3000/"), false),
        "http://localhost:3000"
    );
    assert_eq!(origin_for(None, false), STORE_ORIGIN);
    // A development store is accepted alongside the real one.
    assert!(
        parse(
            &format!("http://localhost:3000/t/{ID}"),
            "http://localhost:3000",
            Channel::Dev
        )
        .is_ok()
    );
}

#[test]
fn pasted_text_looks_like_a_link_or_not() {
    // It judges nothing: another host looks like a link too.
    for value in [
        format!(" https://www.puppyone.ai/t/{ID} "),
        format!("  https://www.puppyone.ai/t/{ID}?release={RELEASE}\n"),
        format!("https://example.com/t/{ID}?release={RELEASE}"),
        format!("http://127.0.0.1:3035/t/{ID}"),
        format!("puppyone://templates/import?id={ID}"),
        format!("puppyone://templates/import?id={ID}&release={RELEASE}"),
    ] {
        assert!(looks_like(&value), "{value}");
    }
    for value in [
        String::new(),
        "hello".into(),
        "hello world".into(),
        "https://www.puppyone.ai/templates".into(),
        "sk-secret https://www.puppyone.ai/t/x".into(),
        format!("see https://www.puppyone.ai/t/{ID}"),
        format!("https://www.puppyone.ai/x/{ID}"),
        "x".repeat(3000),
    ] {
        assert!(!looks_like(&value), "{value}");
    }
    assert!(require_id("0d3b7a4e-1f2a-6b5c-8d9e-0123456789ab").is_err());
}

#[test]
fn only_a_whole_store_link_is_taken_from_the_clipboard() {
    let link = format!("https://www.puppyone.ai/t/{ID}?release={RELEASE}");
    assert_eq!(
        from_copied_text(&format!(" {link}\n"), STORE_ORIGIN, Channel::Stable).as_deref(),
        Some(link.as_str())
    );
    // The app's own link is copied as the store page it names.
    assert_eq!(
        from_copied_text(
            &format!("puppyone://templates/import?id={ID}"),
            STORE_ORIGIN,
            Channel::Stable
        ),
        Some(format!("https://www.puppyone.ai/t/{ID}"))
    );
    for text in [
        format!("Try this: {link}"),
        format!("see {link} for details"),
        format!("https://github.com/t/{ID}"),
        format!("https://evil.example/t/{ID}"),
        format!("{link}#code"),
        format!("puppyone-development://templates/import?id={ID}"),
        "a shopping list".into(),
        "meeting notes".into(),
        String::new(),
    ] {
        assert_eq!(
            from_copied_text(&text, STORE_ORIGIN, Channel::Stable),
            None,
            "{text}"
        );
    }
}
