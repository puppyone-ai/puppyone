use super::{PromptMention, alias, mention, replace};

#[test]
fn computer_suggestions_ignore_email_paths_and_file_chips() {
    for text in ["me@host", "see @doc.txt", "@project/src", "@@team"] {
        assert_eq!(mention(text, &[]), None, "{text}");
    }
    let mut files = [PromptMention {
        reference_id: "file".into(),
        start: 6,
        end: 11,
    }];
    let mut text = "🙂 @C @file".to_owned();
    let range = mention(&text, &files).unwrap();
    assert_eq!(&text[range.clone()], "@C");
    replace(&mut text, &mut files, range, "CNM");
    assert_eq!(text, "🙂 @CNM @file");
    assert_eq!((files[0].start, files[0].end), (8, 13));
    assert_eq!(alias("Studio Mac / 工作"), "Studio-Mac-工作");
}

#[test]
fn attaching_from_plus_preserves_unrelated_text_and_consumes_only_a_bare_trigger() {
    let mut picker = super::DraftComputer::default();
    let mut text = "请看 @team".to_owned();
    picker.toggle_menu();
    assert!(!picker.consume_file_query(&mut text, &mut []));
    assert_eq!(text, "请看 @team");
    picker.toggle_menu();
    text.push_str(" @");
    assert!(picker.consume_file_query(&mut text, &mut []));
    assert_eq!(text, "请看 @team ");
    text.push_str("@CN");
    assert!(picker.consume_file_query(&mut text, &mut []));
    assert_eq!(text, "请看 @team ");
}
