use super::*;
use crate::file_bench::viewers::markdown::core::plans::BlockEmbed;
use core::prelude::v1::test;

#[test]
fn editable_and_read_only_share_identical_plan_classification() {
    let plans = vec![
        Plan {
            element: None,
            source: 0..10,
            presentation: Presentation::BlockAtom(BlockEmbed::new("table", 1u8)),
            delete_units: Vec::new(),
        },
        Plan {
            element: None,
            source: 12..30,
            presentation: Presentation::SourceFallback {
                code: "htmlBlock.malformed",
            },
            delete_units: Vec::new(),
        },
    ];
    let editable = ConformanceSnapshot::from_plans(&plans, true, false);
    let readonly = ConformanceSnapshot::from_plans(&plans, true, true);
    assert_eq!(editable.block_embeds, 1);
    assert_eq!(readonly.block_embeds, 1);
    assert_eq!(editable.source_fallbacks, vec!["htmlBlock.malformed"]);
    assert_eq!(readonly.source_fallbacks, editable.source_fallbacks);
}
