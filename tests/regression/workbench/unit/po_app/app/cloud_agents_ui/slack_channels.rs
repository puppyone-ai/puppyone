use super::*;
use crate::workspace::cloud::chat_apps::Bound;
use core::prelude::v1::test;

fn channel(name: &str, bound: Option<(bool, &str)>) -> SlackChannel {
    SlackChannel {
        id: format!("C{}", name.to_uppercase()),
        name: name.into(),
        private: false,
        member: false,
        members: Some(8),
        bound: bound.map(|(here, state)| Bound {
            here,
            state: Some(state.into()),
            removed: false,
            conversation_id: None,
        }),
    }
}

#[test]
fn a_channel_is_free_here_or_elsewhere() {
    assert_eq!(seat(&channel("kyoto", None)), Seat::Free(Some(8)));
    assert_eq!(seat(&channel("kyoto", Some((true, "active")))), Seat::Here);
    // Still knocking here: picking it lets it in.
    assert_eq!(
        seat(&channel("kyoto", Some((true, "asking")))),
        Seat::Free(Some(8))
    );
    assert_eq!(
        seat(&channel("kyoto", Some((false, "active")))),
        Seat::Elsewhere
    );
    // Removed from it in Slack: "Add again" picks it like a free one.
    let mut removed = channel("kyoto", Some((true, "active")));
    removed.bound.as_mut().unwrap().removed = true;
    assert_eq!(seat(&removed), Seat::Free(Some(8)));
    // Removed while another project has it: still that project's.
    let mut elsewhere = channel("kyoto", Some((false, "active")));
    elsewhere.bound.as_mut().unwrap().removed = true;
    assert_eq!(seat(&elsewhere), Seat::Elsewhere);
}

#[test]
fn the_search_reads_names_with_or_without_the_hash() {
    let all = [channel("kyoto-trip", None), channel("general", None)];
    let names = |q| {
        matching(&all, q)
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["kyoto-trip", "general"]);
    assert_eq!(names("#KYO"), ["kyoto-trip"]);
    assert_eq!(names(" gen "), ["general"]);
    assert!(names("zzz").is_empty());
}
