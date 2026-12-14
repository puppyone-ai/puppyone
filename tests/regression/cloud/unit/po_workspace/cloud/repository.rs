use super::*;
use core::prelude::v1::test;

const API: &str = "https://api.puppyone.ai/api/v1";
const PROJECT: &str = "https://api.puppyone.ai/git/0d3b7a4e-1f2a-4b5c-8d9e-0123456789ab.git";

#[test]
fn remotes_decide_before_any_request() {
    let none: [&str; 1] = ["https://github.com/a/b.git"];
    assert_eq!(
        precheck(none, Some(API), None, true),
        Precheck::Decided(Context::LocalOnly)
    );
    let found = precheck([PROJECT], Some(API), None, true);
    let Precheck::Authorize(target) = found else {
        panic!("{found:?}")
    };
    assert_eq!(
        target,
        Target::ProjectRoot {
            project_id: "0d3b7a4e-1f2a-4b5c-8d9e-0123456789ab".into()
        }
    );
    assert_eq!(
        precheck([PROJECT], Some(API), None, false),
        Precheck::Decided(Context::WrongAccount)
    );
    assert!(matches!(
        precheck(
            [PROJECT],
            Some("https://api.example.test/api/v1"),
            None,
            true
        ),
        Precheck::Decided(Context::WrongHost { .. })
    ));
    // A Scope checkout asks for its exact Scope, never its whole Project.
    let scope =
        "https://api.puppyone.ai/git/0d3b7a4e-1f2a-4b5c-8d9e-0123456789ab/scopes/scope-docs.git";
    assert_eq!(
        precheck([scope], Some(API), None, true),
        Precheck::Authorize(Target::Scope {
            project_id: "0d3b7a4e-1f2a-4b5c-8d9e-0123456789ab".into(),
            scope_id: "scope-docs".into(),
        })
    );
    let other = "https://api.puppyone.ai/git/11111111-1f2a-4b5c-8d9e-0123456789ab.git";
    assert_eq!(
        precheck([PROJECT, other], Some(API), None, true),
        Precheck::Decided(Context::LocatorConflict)
    );
}

#[test]
fn refusals_are_told_apart_and_mapped_to_location_states() {
    let p = "p";
    let state = |r| refused(r, p).0;
    assert_eq!(
        state(Refusal::Auth(AuthError::Http(401))),
        Context::WrongAccount
    );
    assert_eq!(
        state(Refusal::Auth(AuthError::Http(403))),
        Context::NotAuthorized
    );
    assert_eq!(
        state(Refusal::Auth(AuthError::Http(404))),
        Context::NotFound { project: p.into() }
    );
    assert_eq!(
        state(Refusal::Auth(AuthError::Response(
            503,
            None,
            Default::default()
        ))),
        Context::TemporarilyUnavailable
    );
    assert_eq!(
        state(Refusal::Auth(AuthError::Unavailable)),
        Context::TemporarilyUnavailable
    );
    assert_eq!(state(Refusal::Invalid), Context::Mismatch);
    assert_eq!(state(Refusal::Unreadable), Context::NotAuthorized);
    assert_eq!(
        state(Refusal::Auth(AuthError::SessionChanged)),
        Context::Resolving
    );
    assert_eq!(
        Context::WrongAccount.cloud_state(false),
        CloudState::SignedOut
    );
    assert_eq!(
        Context::WrongAccount.cloud_state(true),
        CloudState::Attention
    );
    assert_eq!(
        Context::LocalOnly.cloud_state(true),
        CloudState::Unavailable
    );
    assert_eq!(
        Context::Resolved {
            project: p.into(),
            name: "Docs".into(),
            scope: None,
        }
        .cloud_state(true),
        CloudState::Available
    );
    assert_eq!(
        Context::WrongHost {
            origin: "https://x".into()
        }
        .message(),
        Some(("cloud.message.remote-wrong-host", Some("https://x")))
    );
}
