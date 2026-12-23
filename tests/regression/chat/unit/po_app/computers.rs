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
fn choosing_a_file_replaces_only_the_query_at_the_caret() {
    let mut picker = super::DraftComputer::default();
    let mut text = "请看 @team @CN 后面的内容".to_owned();
    picker.query_at(&text, &[], "请看 @team @CN".len());
    assert_eq!(
        picker.consume_file_query(&mut text, &mut []),
        Some("请看 @team ".len())
    );
    assert_eq!(text, "请看 @team  后面的内容");
}
