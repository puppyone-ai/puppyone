use super::*;
use core::prelude::v1::test;

#[test]
fn suggest_project_name_extracts_first_clean_clause_or_falls_back() {
    assert_eq!(
        suggest_project_name(
            "Build a Q4 revenue dashboard, then export CSV",
            "Project ABCD"
        ),
        "Build a Q4 revenue dashboard"
    );
    assert_eq!(
        suggest_project_name("整理上周会议纪要。生成行动项", "Project ABCD"),
        "整理上周会议纪要"
    );
    assert_eq!(
        suggest_project_name("a\\b/c*d\"e<f>g|h...", "Project ABCD"),
        "a b c d e f g h"
    );
    assert_eq!(
        suggest_project_name("Q4 Plan: milestones? yes", "Project ABCD"),
        "Q4 Plan"
    );
    assert_eq!(
        suggest_project_name("   \n  ", "Project ABCD"),
        "Project ABCD"
    );
    let long = "1234567890123456789012345678901234567890";
    assert_eq!(
        suggest_project_name(long, "Project ABCD").chars().count(),
        32
    );
}
