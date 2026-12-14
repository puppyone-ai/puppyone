use super::super::headings::Headings;
use crate::{
    file_bench::{
        engines::text::{
            buffer::Buffer,
            change::ChangeSet,
            selection::Selection,
            state::{EditorState, Transaction, UserEvent},
        },
        engines::view::extension::{EditorExtension, LinkAction},
        navigation::{Document, ReferenceContext, ReferenceIndex},
        viewers::markdown::{MarkdownExtension, composition::FEATURES, core::syntax::Syntax},
    },
    typography::Scale,
};

#[test]
fn markdown_navigation_uses_syntax_and_reveal_state() {
    let text = "# Title\n\n[[Target|alias]] and [page](Target.md)\n\n`[code](Target.md)`\n\n```\n[[Target]]\n```\n\n![image](Target.md)\n";
    let mut state = EditorState::new(text);
    let mut extension = MarkdownExtension::new(true, Scale::Medium);
    extension.references = Some(ReferenceContext {
        source: "dir/source.md".into(),
        index: std::sync::Arc::new(ReferenceIndex::new(vec![Document {
            path: "dir/Target.md".into(),
            name: "Target.md".into(),
        }])),
    });
    let offset = text.find("alias").unwrap();
    assert_eq!(
        extension.link_at(&state, offset, false).unwrap().action,
        LinkAction::Workspace(vec!["dir/Target.md".into()])
    );
    for value in ["code", "image"] {
        assert!(
            extension
                .link_at(&state, text.find(value).unwrap(), false)
                .is_none()
        );
    }
    assert!(
        extension
            .link_at(&state, text.rfind("Target]]").unwrap(), false)
            .is_none()
    );
    state.selection = Selection::cursor(offset);
    extension.selection_changed(&state, true, false);
    assert!(
        extension.link_at(&state, offset, false).is_none(),
        "editing the source must not navigate"
    );
    assert!(
        extension.link_at(&state, offset, true).is_some(),
        "release revalidates target even after selection reveal"
    );
    extension.live = false;
    assert!(extension.link_at(&state, offset, true).is_none());
}

/// `markdownLinkInteraction.test.ts`: `classifies only executable
/// destinations as navigation`, `fails closed for missing targets,
/// unsafe hrefs, and absent host commands` (without a workspace context
/// a workspace link leads nowhere), `indexes ATX, setext, Unicode, and
/// duplicate heading fragments`, `keeps the pane-local heading index
/// exact across incremental edits`.
#[test]
fn links_navigate_only_to_executable_targets_and_headings_stay_exact() {
    let state = EditorState::new("# Current\n\nText");
    let context = ReferenceContext {
        source: "notes/current.md".into(),
        index: std::sync::Arc::new(ReferenceIndex::new(vec![
            Document {
                path: "notes/current.md".into(),
                name: "current.md".into(),
            },
            Document {
                path: "notes/target.md".into(),
                name: "target.md".into(),
            },
        ])),
    };
    let mut md = MarkdownExtension::new(true, Scale::Medium);
    md.references = Some(context);
    let mut action = |target: &str, wiki: bool| md.link_action(&state, target, wiki);
    assert_eq!(action("#current", false), Some(LinkAction::Position(2)));
    assert_eq!(
        action("target.md", false),
        Some(LinkAction::Workspace(vec!["notes/target.md".into()]))
    );
    assert_eq!(
        action("https://example.com", false),
        Some(LinkAction::External("https://example.com/".into()))
    );
    for (target, wiki) in [
        ("#missing", false),
        ("javascript:alert(1)", false),
        ("missing", true),
    ] {
        assert_eq!(action(target, wiki), None, "{target}");
    }
    let mut bare = MarkdownExtension::new(true, Scale::Medium);
    assert_eq!(bare.link_action(&state, "target.md", false), None);

    let headings = |doc: &Buffer, syntax: &Syntax| {
        let mut keys: Vec<_> = Headings::from_syntax(doc, syntax)
            .entries()
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        keys.sort();
        keys
    };
    let source = "# Hello **world**\n\n设计哲学\n------\n\n# Repeat\n# Repeat";
    let doc = Buffer::new(source);
    let found = headings(&doc, &Syntax::parse(&doc));
    for name in ["hello-world", "设计哲学", "repeat", "repeat-1"] {
        assert!(found.iter().any(|(k, _)| k == name), "{name}");
    }

    let mut state = EditorState::new("# First\n\n设计哲学\n------\n\n# Repeat\n# Repeat");
    let mut syntax = Syntax::parse_with(&state.doc, FEATURES);
    for edit in [
        |t: &str| {
            (
                t.find("First").unwrap()..t.find("First").unwrap() + 5,
                "Renamed",
            )
        },
        |t: &str| {
            (
                t.find("------").unwrap()..t.find("------").unwrap() + 6,
                "ordinary",
            )
        },
        |t: &str| {
            (
                t.rfind("# Repeat").unwrap()..t.rfind("# Repeat").unwrap(),
                "## Inserted\n",
            )
        },
    ] {
        let (range, text) = edit(state.doc.as_str());
        let applied = state
            .apply(Transaction::edit(
                ChangeSet::replace(range, text),
                None,
                UserEvent::Input,
            ))
            .unwrap();
        syntax = Syntax::try_parse_incremental(
            &state.doc,
            &applied.before_doc,
            &syntax,
            &applied.changes,
            FEATURES,
        )
        .map_or_else(|| Syntax::parse_with(&state.doc, FEATURES), |(s, _)| s);
        assert_eq!(
            headings(&state.doc, &syntax),
            headings(&state.doc, &Syntax::parse_with(&state.doc, FEATURES))
        );
    }
    assert!(
        Headings::from_syntax(&state.doc, &syntax)
            .get("#repeat-1")
            .is_some()
    );
}
