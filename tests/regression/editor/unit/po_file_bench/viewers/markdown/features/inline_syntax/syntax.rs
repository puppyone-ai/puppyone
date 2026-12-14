use super::*;
use core::prelude::v1::test;

#[test]
fn inline_syntax_follows_the_product_parser() {
    let found: Vec<_> = emoji("ok :smile: :nope: :+1:")
        .into_iter()
        .map(|(r, e)| (r, e.to_owned()))
        .collect();
    assert_eq!(found, vec![(3..10, "😄".into()), (18..22, "👍".into())]);
    assert_eq!(highlights("a ==b c== d === e"), vec![(2, 7)]);
    assert!(highlights("== spaced ==").is_empty());
    assert_eq!(percent_comments("x %%hidden%% y %%open"), vec![2..12]);
}
