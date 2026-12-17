use super::*;
use core::prelude::v1::test;

#[test]
fn short_answers_stay_whole() {
    assert_eq!(initial_window("a\r\nb\rc"), ("a\nb\nc".to_owned(), false));
}

#[test]
fn long_answers_keep_head_and_tail_and_balance_fences() {
    // A fence open across the cut is closed before the marker and
    // reopened after it.
    let body = "x".repeat(79);
    let mut text = String::from("```ts\n");
    for _ in 0..600 {
        text.push_str(&body);
        text.push('\n');
    }
    let (window, truncated) = initial_window(&text);
    assert!(truncated);
    assert!(utf16_len(&window) <= INITIAL_TEXT_LIMIT + 200);
    let (head, tail) = window
        .split_once("\n\n… long response collapsed …\n\n")
        .expect("marker");
    assert!(head.starts_with("```ts\n") && head.ends_with("\n```"));
    assert!(tail.starts_with("```ts\n"));
    assert!(text.ends_with(tail.trim_start_matches("```ts\n")));
}

#[test]
fn many_blocks_stop_at_the_limit() {
    let text = (0..300)
        .map(|i| format!("Paragraph {i}"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let (window, truncated) = initial_window(&text);
    assert!(truncated);
    assert!(window.ends_with("\n\n… additional blocks collapsed …"));
    assert!(window.contains("Paragraph 238"));
    assert!(!window.contains("Paragraph 239"));
    // List items each count as a block.
    let list = (0..250).map(|i| format!("- item {i}")).collect::<Vec<_>>();
    assert!(initial_window(&list.join("\n")).1);
}
