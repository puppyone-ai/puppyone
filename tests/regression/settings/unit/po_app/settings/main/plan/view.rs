use super::*;
use core::prelude::v1::test;

#[test]
fn other_plans_list_upgrades_first_and_free_last() {
    let view = pricing::resolve_catalog(None);
    let ids = |current| {
        listed(&view, current)
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    };
    use PlanId::{Free, Pro, Team};
    assert_eq!(ids(None), [Free, Pro, Team]);
    assert_eq!(ids(Some(Free)), [Pro, Team]);
    assert_eq!(ids(Some(Pro)), [Team, Free]);
    assert_eq!(ids(Some(Team)), [Pro, Free]);
}

#[test]
fn each_plan_says_what_it_adds_and_team_includes_100_hours() {
    crate::localization::set_current("en");
    let view = pricing::resolve_catalog(None);
    let said = |id| gains(view.plan(id).unwrap());
    assert_eq!(said(PlanId::Free), "5 h a month, 1 GB, 1 cloud computer");
    assert_eq!(
        said(PlanId::Pro),
        "40 h, 10 GB and 5 cloud computers for one person"
    );
    assert_eq!(
        said(PlanId::Team),
        "100 h and 20 GB per person, 1 year of history and an activity log"
    );
}
