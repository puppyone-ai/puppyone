use super::*;
use core::prelude::v1::test;

#[test]
fn display_formulas_are_found_outside_code() {
    let doc = Buffer::new("a\n$$\nE = mc^2\n$$\n```\n$$\nx\n$$\n```\n$$\n\n$$\n");
    let syntax = crate::file_bench::viewers::markdown::core::syntax::Syntax::parse(&doc);
    let found = blocks(&doc, &syntax.code_lines);
    assert_eq!(found.len(), 1);
    assert_eq!(doc.slice(found[0].content.clone()), "E = mc^2");
    assert_eq!(found[0].text, "E = mc²");
}

#[test]
fn incomplete_groups_in_display_and_math_fences_stay_displayable() {
    use crate::file_bench::viewers::markdown::{
        composition::FEATURES,
        core::{plans, state::FeatureStateStore, syntax::Syntax},
    };
    for formula in [r"x^{\", r"\frac{\", r"\sqrt{\", r"\mathbb{\"] {
        for doc_text in [
            format!("$$\n{formula}\n$$\n"),
            format!("```math\n{formula}\n```\n"),
            format!("```math\n{formula}"),
        ] {
            let doc = Buffer::new(&doc_text);
            let syntax = Syntax::parse_with(&doc, FEATURES);
            let compiled = plans::compile(&doc, &syntax, &FeatureStateStore::default(), FEATURES);
            let blocks: Vec<&MathBlock> = compiled
                .iter()
                .filter_map(|p| p.embed()?.model::<MathBlock>())
                .collect();
            assert_eq!(blocks.len(), 1, "expected 1 math block for {doc_text:?}");
            assert!(
                !blocks[0].text.is_empty(),
                "expected displayable text for {doc_text:?}"
            );
        }
    }
}
