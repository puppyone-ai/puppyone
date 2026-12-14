use super::*;
use core::prelude::v1::test;

fn commit(id: &str, created_at: Option<&str>) -> CommitSummary {
    CommitSummary {
        id: id.into(),
        parents: vec![],
        author_name: "A".into(),
        author_email: String::new(),
        created_at: created_at.map(str::to_owned),
        message: id.into(),
        changes: vec![],
    }
}

#[test]
fn commits_group_by_day_newest_first() {
    // 2026-10-25 12:00 UTC; local day math is checked at noon so any
    // zone within ±12h keeps the calendar day.
    let now = 1_792_929_600;
    let today = local_day(now);
    let iso = |(y, m, d): Day| format!("{y:04}-{m:02}-{d:02}T09:00:00+00:00");
    let commits = vec![
        commit("a", Some(&iso(today))),
        commit("b", Some(&iso(local_day(now - 86_400)))),
        commit("c", Some("2026-10-22T10:15:00+08:00")),
        commit("d", Some("2025-01-05T10:15:00+08:00")),
        commit("e", None),
        commit("f", Some(&iso(today))),
    ];
    let rows = timeline(&commits, &HashSet::new(), now);
    let labels: Vec<String> = rows
        .iter()
        .filter_map(|r| match r {
            TimelineRow::Date { label, .. } => Some(label.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        labels,
        [
            "today",
            "yesterday",
            "Oct 22",
            "Jan 5, 2025",
            "Date unavailable"
        ]
    );
    assert_eq!(
        rows[1..4],
        [
            TimelineRow::Date {
                key: format!("{:04}-{:02}-{:02}", today.0, today.1, today.2),
                label: "today".into(),
                collapsed: false
            },
            TimelineRow::Commit(0),
            TimelineRow::Commit(5)
        ]
    );
    // A collapsed day keeps its heading and hides its commits.
    let collapsed: HashSet<String> = ["2026-10-22".to_owned()].into();
    let rows = timeline(&commits, &collapsed, now);
    assert!(!rows.contains(&TimelineRow::Commit(2)));
    assert_eq!(compact(1234), "1.2K");
    assert_eq!(compact(78), "78");
}
