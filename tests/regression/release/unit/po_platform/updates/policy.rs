use super::*;
use core::prelude::v1::test;

fn channel_of(version: &str) -> Channel {
    if version.contains("internal") {
        Channel::Internal
    } else {
        Channel::Stable
    }
}

/// `desktopUpdatePolicy.test.mjs`.
#[test]
fn only_a_strictly_newer_candidate_is_accepted() {
    for (current, candidate) in [
        ("0.3.13", "0.3.14"),
        ("0.3.13-internal.33", "0.3.13-internal.34"),
        ("0.3.13-internal.33", "0.3.14-internal.1"),
    ] {
        let e = evaluate(channel_of(current), current, Some(candidate));
        assert!(
            e.allowed && e.relation == Relation::Newer,
            "{current} -> {candidate}"
        );
    }
    for (current, candidate, relation) in [
        ("0.3.13", "0.3.13", Relation::Same),
        ("0.3.13", "0.3.11", Relation::Older),
        ("0.3.13", "0.1.14", Relation::Older),
        ("0.3.13-internal.33", "0.3.13-internal.32", Relation::Older),
    ] {
        let e = evaluate(channel_of(current), current, Some(candidate));
        assert!(
            !e.allowed && e.relation == relation,
            "{current} -> {candidate}"
        );
    }
}

#[test]
fn semver_prerelease_ordering_is_canonical() {
    let ordered = [
        "1.0.0-alpha",
        "1.0.0-alpha.1",
        "1.0.0-alpha.beta",
        "1.0.0-beta",
        "1.0.0-beta.2",
        "1.0.0-beta.11",
        "1.0.0-rc.1",
        "1.0.0",
    ];
    for pair in ordered.windows(2) {
        assert_eq!(
            compare(&parse(pair[1]).unwrap(), &parse(pair[0]).unwrap()),
            Ordering::Greater,
            "{pair:?}"
        );
    }
    assert_eq!(
        compare(
            &parse("1.0.0+build.2").unwrap(),
            &parse("1.0.0+build.1").unwrap()
        ),
        Ordering::Equal
    );
    for bad in ["01.0.0", "1.01.0", "1.0.01", "1.0.0-alpha.01", "1.0"] {
        assert_eq!(parse(bad), None, "{bad}");
    }
}

#[test]
fn wrong_channel_and_malformed_input_fail_closed() {
    for (channel, current, candidate) in [
        (Channel::Stable, "0.3.13", "0.3.14-internal.1"),
        (Channel::Internal, "0.3.13-internal.33", "0.3.14"),
    ] {
        let e = evaluate(channel, current, Some(candidate));
        assert!(!e.allowed && !e.channel_compatible && e.relation == Relation::Newer);
    }
    for (current, candidate) in [
        ("not-semver", Some("0.3.14")),
        ("0.3.13", Some("v0.3.14")),
        ("0.3.13", Some(" 0.3.14")),
        ("0.3.13", None),
    ] {
        let e = evaluate(Channel::Stable, current, candidate);
        assert!(!e.allowed && e.relation == Relation::Invalid);
    }
}
