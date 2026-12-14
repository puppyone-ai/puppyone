use super::*;

fn kind(raw: &str) -> String {
    match parse_intent(raw) {
        None => "text".into(),
        Some(Intent::External { href, label, .. }) => format!("external {label} {href}"),
        Some(Intent::Workspace {
            target,
            label,
            syntax,
            ..
        }) => format!("workspace {syntax:?} {label} {target}"),
        Some(Intent::Denied { reason, .. }) => format!("denied {reason:?}"),
    }
}

#[test]
fn whole_values_are_recognised_like_the_product() {
    assert_eq!(kind("plain text"), "text");
    assert_eq!(kind("see https://example.com"), "text");
    assert_eq!(
        kind(" https://example.com/a?b=1 "),
        "external https://example.com/a?b=1 https://example.com/a?b=1"
    );
    assert_eq!(
        kind("HTTPS://Example.com"),
        "external HTTPS://Example.com https://example.com/"
    );
    assert_eq!(kind("mailto:a@b.c"), "external mailto:a@b.c mailto:a@b.c");
    assert_eq!(
        kind("[Docs](https://example.com/docs)"),
        "external Docs https://example.com/docs"
    );
    assert_eq!(
        kind("[Notes](notes/today.md)"),
        "workspace MarkdownLink Notes notes/today.md"
    );
    assert_eq!(
        kind("[[Roadmap|the plan]]"),
        "workspace WikiLink the plan Roadmap"
    );
    assert_eq!(
        kind("./data/q3.csv"),
        "workspace WorkspacePath ./data/q3.csv ./data/q3.csv"
    );
    assert_eq!(kind("javascript:alert(1)"), "denied UnsafeProtocol");
    assert_eq!(kind("https://user:pw@example.com"), "denied Credentials");
    // A leading slash is a workspace path before it could be a URL.
    assert_eq!(
        kind("//example.com"),
        "workspace WorkspacePath //example.com //example.com"
    );
    assert_eq!(kind("[x](//example.com)"), "denied InvalidUrl");
    assert_eq!(kind("https://example.com/%0a"), "denied ControlCharacter");
    assert_eq!(kind("a\u{7}b"), "denied ControlCharacter");
    // Times and ratios are not schemes.
    assert_eq!(kind("12:30"), "text");
}

#[test]
fn workspace_references_take_the_host_resolution() {
    let resolver = |target: &str| {
        (target == "Roadmap").then(|| Resolution {
            exists: true,
            ambiguous: false,
            path: Some("docs/Roadmap.md".into()),
            candidates: vec!["docs/Roadmap.md".into()],
        })
    };
    let found = resolve("[[Roadmap]]", Some(&resolver)).unwrap();
    assert!(
        matches!(&found, Reference::Workspace { status: Status::Resolved, candidates, .. } if candidates == &vec!["docs/Roadmap.md".to_string()])
    );
    assert!(can_open(&found));
    let missing = resolve("[[Elsewhere]]", Some(&resolver)).unwrap();
    assert!(matches!(
        missing,
        Reference::Workspace {
            status: Status::Missing,
            ..
        }
    ));
    assert!(!can_open(&missing));
    // Not in the Explorer yet, but with paths to try: openable.
    let elsewhere = |_: &str| {
        Some(Resolution {
            candidates: vec!["data/table.csv".into()],
            ..Resolution::default()
        })
    };
    let unresolved = resolve("./data/table.csv", Some(&elsewhere)).unwrap();
    assert!(matches!(
        unresolved,
        Reference::Workspace {
            status: Status::Unresolved,
            ..
        }
    ));
    assert!(can_open(&unresolved));
}

/// `documentNavigation.test.ts` with the product's inputs: only
/// complete, intentional references are recognised; unsafe external
/// targets are denied; resolved, ambiguous (with candidates) and
/// external references can open while missing and forged ones cannot.
#[test]
fn the_product_reference_cases_route_like_the_product() {
    assert_eq!(
        kind("https://example.com/docs"),
        "external https://example.com/docs https://example.com/docs"
    );
    assert_eq!(
        kind("[Docs](https://example.com/docs)"),
        "external Docs https://example.com/docs"
    );
    assert_eq!(
        kind("[[Spec|Design spec]]"),
        "workspace WikiLink Design spec Spec"
    );
    assert_eq!(
        kind("[Spec](../notes/spec.md)"),
        "workspace MarkdownLink Spec ../notes/spec.md"
    );
    assert_eq!(
        kind("./notes/spec.md"),
        "workspace WorkspacePath ./notes/spec.md ./notes/spec.md"
    );
    assert_eq!(kind("spec.md"), "text");
    assert_eq!(kind("Read https://example.com"), "text");
    assert_eq!(kind("javascript:alert(1)"), "denied UnsafeProtocol");
    assert_eq!(
        kind("https://user:secret@example.com"),
        "denied Credentials"
    );
    assert_eq!(
        kind("https://example.com/%0aattack"),
        "denied ControlCharacter"
    );

    let resolver = |target: &str| match target {
        "Spec" => Some(Resolution {
            exists: true,
            ambiguous: false,
            path: Some("notes/spec.md".into()),
            candidates: vec!["notes/spec.md".into()],
        }),
        "Duplicate" => Some(Resolution {
            exists: false,
            ambiguous: true,
            path: None,
            candidates: vec!["a/duplicate.md".into(), "b/duplicate.md".into()],
        }),
        _ => Some(Resolution::default()),
    };
    let open = |raw: &str| can_open(&resolve(raw, Some(&resolver)).unwrap());
    assert!(open("https://example.com/docs"));
    assert!(open("[[Spec]]"));
    assert!(open("[[Duplicate]]"));
    assert!(!open("[[Missing]]"));
    assert!(!open("javascript:alert(1)"));
    assert!(matches!(
        resolve("[[Duplicate]]", Some(&resolver)),
        Some(Reference::Workspace { candidates, .. }) if candidates.len() == 2
    ));
}
