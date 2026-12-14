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
    use PlanId::{Enterprise, Free, Team};
    assert_eq!(ids(None), [Free, Team, Enterprise]);
    assert_eq!(ids(Some(Free)), [Team, Enterprise]);
    assert_eq!(ids(Some(Team)), [Enterprise, Free]);
    assert_eq!(ids(Some(Enterprise)), [Team, Free]);
}

#[test]
fn each_plan_says_what_it_adds_and_enterprise_only_its_difference() {
    crate::localization::set_current("en");
    let view = pricing::resolve_catalog(None);
    let said = |id| gains(view.plan(id).unwrap());
    assert_eq!(said(PlanId::Free), "5 h a month, 1 GB, 1 project online");
    assert_eq!(
        said(PlanId::Team),
        "40 h and 10 GB per person, 20 projects each, members and roles"
    );
    assert_eq!(
        said(PlanId::Enterprise),
        "Everything in Team, plus 20 GB per person, 1 year of history and an activity log"
    );
}
