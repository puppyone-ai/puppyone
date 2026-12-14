use super::*;
use crate::platform::templates::package::fixtures::{ID, RELEASE, package};
use core::prelude::v1::test;
use std::sync::Mutex;

struct Fake {
    public: bool,
    bytes: Vec<u8>,
    descriptor: Value,
    asked: Mutex<Vec<String>>,
}
fn detail() -> Value {
    json!({"id": ID, "release_id": RELEASE, "name": "Weekly plan",
        "description": "Plan a week.", "version": "1.0.0", "author": "Puppyone",
        "locale": "zh", "file_count": 2, "icon": "🗓️", "delivery": "github"})
}
impl Fetch for std::sync::Arc<Fake> {
    fn get(&self, url: &str, _: Duration, max: usize) -> Result<Response, String> {
        self.asked.lock().unwrap().push(format!("GET {url}"));
        if url.contains("/package") {
            assert!(max >= self.bytes.len());
            return Ok((200, self.bytes.clone()));
        }
        // The card's details: the descriptor's fields stand in for any
        // the test changes.
        let mut detail = detail();
        if let Some(changes) = self.descriptor["detail"].as_object() {
            for (key, value) in changes {
                detail[key] = value.clone();
            }
        }
        Ok((200, serde_json::to_vec(&detail).unwrap()))
    }
    fn post_json(
        &self,
        url: &str,
        body: &Value,
        _: Duration,
        _: usize,
    ) -> Result<Response, String> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("POST {url} {body}"));
        if !self.public {
            return Ok((401, b"{}".to_vec()));
        }
        Ok((200, serde_json::to_vec(&self.descriptor).unwrap()))
    }
}

#[test]
fn a_link_resolves_to_its_details_and_verified_files() {
    let (bytes, descriptor) = package(&[("Plan.md", "# Week"), ("a/b.md", "b")]);
    let fake = std::sync::Arc::new(Fake {
        public: true,
        bytes,
        descriptor: descriptor.clone(),
        asked: Default::default(),
    });
    let store = Store::new(
        link::STORE_ORIGIN.into(),
        Channel::Dev,
        Box::new(fake.clone()),
    );
    let detail = store
        .resolve(&format!("https://www.puppyone.ai/t/{ID}"), "zh-Hans")
        .unwrap();
    assert_eq!(detail.name, "Weekly plan");
    assert!(!detail.requires_sign_in);
    assert_eq!(
        detail.share_url,
        format!("https://www.puppyone.ai/t/{ID}?release={RELEASE}")
    );
    let plan = store.download(ID, RELEASE, |_| unreachable!(), 0).unwrap();
    assert_eq!(plan.initial_open.as_deref(), Some("Plan.md"));
    let asked = fake.asked.lock().unwrap().clone();
    assert_eq!(
        asked[0],
        format!("GET https://www.puppyone.ai/api/templates/{ID}?locale=zh")
    );
    assert!(asked[1].starts_with(&format!(
        "POST https://www.puppyone.ai/api/templates/{ID}/download"
    )));
    // A template the store keeps for accounts goes through the account.
    let private = std::sync::Arc::new(Fake {
        public: false,
        bytes: fake.bytes.clone(),
        descriptor: descriptor.clone(),
        asked: Default::default(),
    });
    let store = Store::new(link::STORE_ORIGIN.into(), Channel::Dev, Box::new(private));
    assert_eq!(
        store.download(ID, RELEASE, |_| Err(SIGNED_OUT.into()), 0),
        Err(SIGNED_OUT.into())
    );
    assert!(
        store
            .download(ID, RELEASE, |_| Ok(descriptor.clone()), 0)
            .is_ok()
    );
    // A descriptor cannot send the app elsewhere.
    let mut elsewhere = descriptor.clone();
    elsewhere["download_url"] = json!("https://evil.example/package.zip");
    assert!(
        store
            .download(ID, RELEASE, |_| Ok(elsewhere.clone()), 0)
            .unwrap_err()
            .contains("destination")
    );
}

fn fake(public: bool, descriptor: Value) -> std::sync::Arc<Fake> {
    let (bytes, _) = package(&[("Plan.md", "# Week"), ("a/b.md", "b")]);
    std::sync::Arc::new(Fake {
        public,
        bytes,
        descriptor,
        asked: Default::default(),
    })
}
fn store_of(fake: &std::sync::Arc<Fake>) -> Store {
    Store::new(
        link::STORE_ORIGIN.into(),
        Channel::Stable,
        Box::new(fake.clone()),
    )
}
fn asked(fake: &std::sync::Arc<Fake>) -> Vec<String> {
    fake.asked.lock().unwrap().clone()
}
const DOWNLOAD: &str =
    "https://www.puppyone.ai/api/templates/0d3b7a4e-1f2a-4b5c-8d9e-0123456789ab/download";

/// `creates a public template with no account`: the store answers
/// anonymously, the account is never asked, and the package comes from
/// the store's own route for this template.
#[test]
fn a_public_template_needs_no_account_and_comes_from_its_own_route() {
    let (_, mut descriptor) = package(&[("Plan.md", "# Week"), ("a/b.md", "b")]);
    let route = format!("/api/templates/{ID}/package?release={RELEASE}");
    descriptor["download_url"] = json!(route);
    let fake = fake(true, descriptor);
    let plan = store_of(&fake)
        .download(ID, RELEASE, |_| unreachable!("no account"), 0)
        .unwrap();
    assert_eq!(plan.files.len(), 2);
    assert_eq!(
        asked(&fake),
        [
            format!("POST {DOWNLOAD} {}", json!({ "release_id": RELEASE })),
            format!("GET https://www.puppyone.ai{route}"),
        ]
    );
}

/// `rejects unauthenticated downloads and arbitrary download hosts`,
/// `accepts the store's package address only for this template`: the
/// store was asked once and nothing was downloaded.
#[test]
fn only_this_templates_package_address_is_downloaded() {
    let (_, descriptor) = package(&[("Plan.md", "# Week"), ("a/b.md", "b")]);
    let signed_out = fake(false, descriptor.clone());
    assert_eq!(
        store_of(&signed_out).download(ID, RELEASE, |_| Err(SIGNED_OUT.into()), 0),
        Err(SIGNED_OUT.into())
    );
    assert_eq!(asked(&signed_out).len(), 1);
    let route = format!("/api/templates/{ID}/package?release={RELEASE}");
    for destination in [
        "https://example.com/stolen".to_owned(),
        format!("/api/templates/6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b/package?release={RELEASE}"),
        "/api/template-packages?key=packages/x".into(),
        "/somewhere-else".into(),
        format!("https://user:secret@www.puppyone.ai{route}"),
        format!("http://www.puppyone.ai{route}"),
        format!("https://www.puppyone.ai.example.com{route}"),
    ] {
        let mut elsewhere = descriptor.clone();
        elsewhere["download_url"] = json!(destination);
        for public in [true, false] {
            let fake = fake(public, elsewhere.clone());
            let error = store_of(&fake)
                .download(ID, RELEASE, |_| Ok(elsewhere.clone()), 0)
                .unwrap_err();
            assert!(error.contains("destination"), "{destination}: {error}");
            assert_eq!(asked(&fake).len(), 1, "{destination}");
        }
    }
}

/// `electron.cloud-auth-service.test.mjs`: "rejects ... malformed requests
/// without dispatch" — an id that is not a template's is refused before
/// the store or the account is asked anything.
#[test]
fn a_malformed_template_id_is_refused_before_anything_is_sent() {
    let (_, descriptor) = package(&[("Plan.md", "# Week")]);
    let fake = fake(false, descriptor);
    for (id, release) in [("../../private", RELEASE), (ID, "../../private")] {
        assert!(
            store_of(&fake)
                .download(id, release, |_| unreachable!("no account"), 0)
                .is_err()
        );
    }
    assert!(asked(&fake).is_empty());
}

/// `describes a template for the card and says when it needs an
/// account`, `pins the preview's selected release`.
#[test]
fn the_card_describes_the_pinned_release_and_whether_it_needs_an_account() {
    let link = format!("https://www.puppyone.ai/t/{ID}?release={RELEASE}");
    let github = fake(true, json!({"detail": {"file_count": 12, "icon": "🤝"}}));
    let detail = store_of(&github).resolve(&link, "zh-Hans").unwrap();
    assert_eq!(
        (
            detail.file_count,
            detail.icon.as_deref(),
            detail.requires_sign_in
        ),
        (Some(12), Some("🤝"), false)
    );
    assert_eq!(detail.release_id, RELEASE);
    assert_eq!(
        asked(&github),
        [format!(
            "GET https://www.puppyone.ai/api/templates/{ID}?locale=zh&release={RELEASE}"
        )]
    );
    let managed = fake(
        true,
        json!({"detail": {"delivery": "managed", "file_count": "12", "icon": null}}),
    );
    let detail = store_of(&managed).resolve(&link, "en").unwrap();
    assert_eq!(
        (detail.file_count, detail.icon, detail.requires_sign_in),
        (None, None, true)
    );
    // Another release than the one the link pins is not this template.
    let moved = fake(
        true,
        json!({"detail": {"release_id": "6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b"}}),
    );
    assert!(store_of(&moved).resolve(&link, "en").is_err());
}
