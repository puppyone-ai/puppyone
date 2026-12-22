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
