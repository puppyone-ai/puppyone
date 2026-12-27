use super::*;
use core::prelude::v1::test;
use po_client::cloud_access::workspace_agents::ConnectedAgent;

fn agent(id: &str, active: bool) -> WorkspaceAgent {
    WorkspaceAgent {
        agent: ConnectedAgent {
            id: id.into(),
            name: id.into(),
            avatar: None,
            admission: Admission::SignIn,
            grant_id: format!("g-{id}"),
            connected_at: String::new(),
            expires_at: None,
        },
        active,
        busy: active,
        last_active_at: None,
        activity_known: true,
    }
}

/// `agentPresenceMotion`: only a working Header mark would hop, and none
/// for a person who asked for less motion (lists and cards never hop).
#[test]
fn only_a_working_header_mark_hops_and_never_with_reduced_motion() {
    assert!(hops(true, true, false));
    assert!(!hops(true, true, true));
    assert!(!hops(false, true, false));
    assert!(!hops(true, false, false));
}

/// `CloudWorkspaceAgentsTool`: quiet while nobody works; who works, by
/// name or by count, and what they do, while they do; the one just done
/// for a while after; an Agent asking to join first.
#[test]
fn the_header_entry_says_who_works_and_who_asks() {
    let request = AgentRequest {
        id: "r".into(),
        name: "Codex".into(),
        avatar: None,
        admission: Admission::SignIn,
        requested_at: "2026-10-30T12:00:00Z".into(),
        expires_at: String::new(),
    };
    let quiet = [named("a", "Grok Bot", false), named("b", "Cursor", false)];
    assert_eq!(presence(&quiet, &[], true, None), Presence::Quiet);
    let one = [named("a", "Grok Bot", true), named("b", "Cursor", false)];
    assert_eq!(
        presence(&one, &[], true, None),
        Presence::Working("Grok Bot".into(), Doing::Busy)
    );
    // Quiet a while between commands, it is thinking.
    let mut thinking = one.clone();
    thinking[0].busy = false;
    assert_eq!(
        presence(&thinking, &[], true, None),
        Presence::Working("Grok Bot".into(), Doing::Thinking)
    );
    let two = [named("a", "Grok Bot", true), named("b", "Cursor", true)];
    assert_eq!(
        presence(&two, &[], true, None),
        Presence::Working("2 agents".into(), Doing::Several)
    );
    // Just stopped, it is done; anyone at work speaks over it.
    assert_eq!(
        presence(&quiet, &[], true, Some(&quiet[1])),
        Presence::Done("Cursor".into())
    );
    assert_eq!(
        presence(&one, &[], true, Some(&one[1])),
        Presence::Working("Grok Bot".into(), Doing::Busy)
    );
    assert_eq!(
        presence(&two, std::slice::from_ref(&request), true, None),
        Presence::Asking
    );
    // Someone who may not answer a request sees who works instead.
    assert_eq!(
        presence(&one, &[request], false, None),
        Presence::Working("Grok Bot".into(), Doing::Busy)
    );
    assert_eq!(
        [Doing::Busy, Doing::Thinking, Doing::Several].map(Doing::says),
        ["is working", "is thinking", "are working"]
    );
}

/// The working dots rise one after another, each back at rest for the
/// second half of its cycle.
#[test]
fn the_working_dots_rise_in_turn() {
    assert!((dot_rise(0.25, 0) - 1.).abs() < 1e-6);
    assert!(dot_rise(0.25, 1) < dot_rise(0.25, 0));
    assert!((dot_rise(0.375, 1) - 1.).abs() < 1e-6);
    assert!((dot_rise(0.5, 2) - 1.).abs() < 1e-6);
    for index in 0..3 {
        assert_eq!(dot_rise(0.9, index), 0.);
    }
}

fn named(id: &str, name: &str, active: bool) -> WorkspaceAgent {
    let mut agent = agent(id, active);
    agent.agent.name = name.into();
    agent
}

/// `AgentAvatarMark`: the picture an Agent chose when it connected,
/// over anything read from its name; "other" is a choice of no brand,
/// and a picture this build does not know is no choice at all. Without
/// a brand it is its own creature, never a letter of its name.
#[test]
fn an_agent_shows_the_brand_it_chose_else_its_names_else_a_creature() {
    let brand =
        |name: &str, avatar: Option<&str>| agent_brand(name, avatar).map(|b| b.id.into_owned());
    assert_eq!(brand("Grok Bot", None).as_deref(), Some("grok-bot"));
    assert_eq!(brand("Research helper", None), None);
    assert_eq!(brand("秘书小陈", None), None);
    assert_eq!(
        brand("薄肌孙教练", Some("grok-bot")).as_deref(),
        Some("grok-bot")
    );
    assert_eq!(brand("Claude helper", Some("other")), None);
    assert_eq!(
        brand("Codex", Some("a-picture-this-build-does-not-know")).as_deref(),
        Some("codex")
    );
}

/// `CloudWorkspaceAgentsPanel`: concise row copy — live state or short
/// recency without boilerplate prefixes, and expiry/join metadata that
/// only tags link admission.
#[test]
fn a_panel_row_keeps_status_and_access_concise() {
    let now = 1_793_361_600; // 2026-10-30T12:00:00Z
    let mut working = named("c1", "Codex", true);
    working.agent.expires_at = Some("2026-11-29T12:00:00Z".into());
    let mut earlier = named("c2", "Grok Bot", false);
    earlier.last_active_at = Some("2026-10-30T10:00:00Z".into());
    earlier.agent.connected_at = "2026-10-30T09:00:00Z".into();
    earlier.agent.admission = Admission::Link;
    let mut idle = named("c3", "Cursor", false);
    idle.agent.connected_at = "2026-10-29T12:00:00Z".into();

    let face = row_face(&working, now);
    assert!(face.live);
    assert_eq!(
        (face.name.as_str(), face.when.as_str()),
        ("Codex", "Working")
    );
    assert_eq!(face.detail.as_deref(), Some("Ends Nov 29"));
    let mut thinking = working.clone();
    thinking.busy = false;
    let face = row_face(&thinking, now);
    assert!(face.live);
    assert_eq!(face.when, "Thinking");

    let face = row_face(&earlier, now);
    assert!(!face.live);
    assert_eq!(face.when, "2 hours ago");
    assert_eq!(face.detail.as_deref(), Some("Via link · Since Oct 30"));

    let face = row_face(&idle, now);
    assert_eq!(face.when, "No recent work");
    assert_eq!(face.detail.as_deref(), Some("Since Oct 29"));

    let roster = [idle, earlier, working];
    let ordered = header_stack_agents(&roster);
    let ids: Vec<&str> = ordered.iter().map(|a| a.agent.id.as_str()).collect();
    assert_eq!(ids, ["c1", "c2", "c3"]);
}
