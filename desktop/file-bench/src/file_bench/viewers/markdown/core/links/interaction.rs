//! Rendered Markdown link interaction policy
//! (product `core/state/markdownLinkInteraction.ts`).
use super::{model::find_links, references::resolve_reference, wiki::find_wiki_links};
use crate::file_bench::{
    viewers::markdown::{
        core::syntax::{Element, Kind, Syntax},
        platform::brokers::link::safe_href,
    },
    navigation::{self, ReferenceContext, Resolution},
    engines::text::buffer::Buffer,
    engines::view::extension::{LinkAction, LinkActivation},
};
use std::ops::Range;

/// Decide whether clicking at `offset` activates a rendered link, wiki link,
/// inline HTML anchor, or bidirectional footnote marker.
pub fn link_activation(
    doc: &Buffer,
    syntax: &Syntax,
    reveal: Option<&Range<usize>>,
    references: Option<&ReferenceContext>,
    offset: usize,
    release: bool,
    mut heading_position: impl FnMut(&str) -> Option<usize>,
) -> Option<LinkActivation> {
    // Elements are sorted by `range.start`; inspect only candidates starting
    // at or before `offset`.
    let upper = syntax.elements.partition_point(|e| e.range.start <= offset);
    // A footnote marker jumps to its definition, and a definition to its
    // first reference (FootnoteMarkerWidget).
    if let Some(note) = syntax.elements[..upper].iter().rev().find(|e| {
        matches!(e.kind, Kind::FootnoteReference | Kind::FootnoteDefinition)
            && e.range.contains(&offset)
            && (release || reveal != Some(&e.range))
    }) {
        return Some(LinkActivation {
            label: note.range.clone(),
            key: format!("footnote:{:?}:{}", note.kind, note.href.as_deref()?),
            action: LinkAction::Position(syntax.footnotes.target(note)?),
        });
    }
    let element = syntax.elements[..upper].iter().rev().find(|element| {
        (matches!(element.kind, Kind::Link | Kind::WikiLink)
            || element.kind == Kind::InlineHtml && element.href.is_some())
            && element
                .content
                .as_ref()
                .is_some_and(|range| range.contains(&offset))
            && (release || reveal != Some(&element.range))
    })?;
    let (target, wiki) = link_target(doc, element)?;
    let target = target.trim();
    let key = format!("{}:{target}", if wiki { "wiki" } else { "href" });
    Some(LinkActivation {
        key,
        action: resolve_link_action(references, target, wiki, &mut heading_position)?,
        label: element.content.clone()?,
    })
}

/// The target a link element names as written — a wiki link's target, an
/// inline or reference link's href, an autolink's address, an inline HTML
/// anchor's `href` — and whether it is a wiki link. Navigation and the
/// backlink index read links through this one place.
pub fn link_target(doc: &Buffer, element: &Element) -> Option<(String, bool)> {
    let source_cow = doc.slice_cow(element.range.clone());
    let source = source_cow.as_ref();
    let wiki = element.kind == Kind::WikiLink;
    let target = if wiki {
        find_wiki_links(source).first()?.target.clone()
    } else if element.kind == Kind::InlineHtml {
        element.href.clone()?
    } else {
        find_links(source)
            .first()
            .map(|link| link.href.clone())
            .or_else(|| {
                source.starts_with('<').then(|| {
                    doc.slice_cow(element.content.clone().unwrap())
                        .trim()
                        .to_owned()
                })
            })
            // A bare URL, or a reference link's definition.
            .or_else(|| element.href.clone())?
    };
    Some((target, wiki))
}

/// Where an authored link target leads in the workspace: the host's
/// resolution and the fragment it names (`note.md#Intro`). `None` for an
/// in-document fragment, an external URL, an unsafe href, or a target the
/// metadata neither finds nor offers paths for.
pub fn workspace_destination(
    context: &ReferenceContext,
    target: &str,
    wiki: bool,
) -> Option<(Resolution, Option<String>)> {
    let target = target.trim();
    let href = if wiki {
        target.to_owned()
    } else {
        safe_href(target)?
    };
    if href.starts_with('#') || !wiki && url::Url::parse(&href).is_ok() {
        return None;
    }
    resolve_workspace(context, &href, wiki)
}

fn resolve_workspace(
    context: &ReferenceContext,
    href: &str,
    wiki: bool,
) -> Option<(Resolution, Option<String>)> {
    let resolved = resolve_reference(context, href, wiki)?;
    // Missing: nothing to open.
    if !resolved.exists && resolved.candidates.is_empty() {
        return None;
    }
    // The heading a link names (`note.md#Intro`, `[[Note#Intro]]`).
    let target = if wiki {
        href.to_owned()
    } else {
        navigation::markdown_target(href)?
    };
    let fragment = navigation::target_fragment(&target).map(str::to_owned);
    Some((resolved, fragment))
}

/// Classify where an authored link target leads (in-document heading,
/// external URL, or workspace document) through the canonical URL policy.
pub fn resolve_link_action(
    references: Option<&ReferenceContext>,
    target: &str,
    wiki: bool,
    mut heading_position: impl FnMut(&str) -> Option<usize>,
) -> Option<LinkAction> {
    let href = if wiki {
        target.to_owned()
    } else {
        safe_href(target)?
    };
    let action = if href.starts_with('#') {
        LinkAction::Position(heading_position(&href)?)
    } else if !wiki && url::Url::parse(&href).is_ok() {
        LinkAction::External(href)
    } else {
        let context = references?;
        // Not in an index that covers only part of the workspace: its paths
        // are tried in order, as a CSV cell's are
        // (`resolveWorkspaceCandidatesOnOpen`).
        let (resolved, fragment) = resolve_workspace(context, &href, wiki)?;
        let own = resolved.exists && resolved.path.as_deref() == Some(&context.source);
        match fragment {
            // This document's own heading: a jump, whatever the syntax.
            Some(fragment) if own => LinkAction::Position(heading_position(&fragment)?),
            // `openWorkspaceCandidateAt`: the document opens, then reveals it.
            Some(fragment) => LinkAction::WorkspaceAt {
                paths: resolved.candidates,
                fragment,
            },
            None => LinkAction::Workspace(resolved.candidates),
        }
    };
    Some(action)
}

#[cfg(test)]
mod unit_tests {
    use super::super::headings::Headings;
    use crate::{
        file_bench::{
            viewers::markdown::{MarkdownExtension, composition::FEATURES, core::syntax::Syntax},
            navigation::{Document, ReferenceContext, ReferenceIndex},
            engines::text::{
                buffer::Buffer,
                change::ChangeSet,
                selection::Selection,
                state::{EditorState, Transaction, UserEvent},
            },
            engines::view::extension::{EditorExtension, LinkAction},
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
        // Editable live preview requires ⌘/Ctrl-click so a plain click edits.
        assert!(extension.link_at(&state, offset, false, false).is_none());
        assert_eq!(
            extension.link_at(&state, offset, false, true).unwrap().action,
            LinkAction::Workspace(vec!["dir/Target.md".into()])
        );
        for value in ["code", "image"] {
            assert!(
                extension
                    .link_at(&state, text.find(value).unwrap(), false, true)
                    .is_none()
            );
        }
        assert!(
            extension
                .link_at(&state, text.rfind("Target]]").unwrap(), false, true)
                .is_none()
        );
        state.selection = Selection::cursor(offset);
        extension.selection_changed(&state, true, false);
        assert!(
            extension.link_at(&state, offset, false, false).is_none(),
            "editing the source must not navigate"
        );
        assert!(
            extension.link_at(&state, offset, false, true).is_some(),
            "⌘/Ctrl-click still follows a link whose source is revealed"
        );
        // A read-only document (a large file) follows a plain click in live preview.
        extension.read_only = true;
        assert!(extension.link_at(&state, offset, true, false).is_some());
        // Source text follows only ⌘/Ctrl-click: a plain click places the
        // caret.
        extension.live = false;
        assert!(extension.link_at(&state, offset, true, false).is_none());
        assert!(extension.link_at(&state, offset, false, false).is_none());
        assert_eq!(
            extension.link_at(&state, offset, false, true).unwrap().action,
            LinkAction::Workspace(vec!["dir/Target.md".into()])
        );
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
        let documents = vec![
            Document {
                path: "notes/current.md".into(),
                name: "current.md".into(),
            },
            Document {
                path: "notes/target.md".into(),
                name: "target.md".into(),
            },
            Document {
                path: "notes/My Note.md".into(),
                name: "My Note.md".into(),
            },
        ];
        let context = ReferenceContext {
            source: "notes/current.md".into(),
            index: std::sync::Arc::new(ReferenceIndex::complete(documents.clone())),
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
        // `openWorkspaceCandidateAt`: another document opens at the heading
        // its fragment names; this document's own fragment stays a jump.
        for (target, wiki) in [
            ("target.md#Next%20Steps", false),
            ("target#Next Steps", true),
        ] {
            assert_eq!(
                action(target, wiki),
                Some(LinkAction::WorkspaceAt {
                    paths: vec!["notes/target.md".into()],
                    fragment: "Next Steps".into()
                }),
                "{target}"
            );
        }
        assert_eq!(
            action("target.md#", false),
            Some(LinkAction::Workspace(vec!["notes/target.md".into()]))
        );
        assert_eq!(
            action("current.md#current", false),
            Some(LinkAction::Position(2))
        );
        // A wiki link to this document's own heading jumps in place too.
        assert_eq!(action("current#Current", true), Some(LinkAction::Position(2)));
        assert_eq!(action("current#missing", true), None);
        // A workspace path with a space renders as a link, and opens as one.
        for target in ["My Note.md", "My%20Note.md#Intro"] {
            assert!(
                matches!(
                    action(target, false),
                    Some(LinkAction::Workspace(paths) | LinkAction::WorkspaceAt { paths, .. })
                        if paths == ["notes/My Note.md"]
                ),
                "{target}"
            );
        }
        for (target, wiki) in [
            ("#missing", false),
            ("javascript:alert(1)", false),
            ("missing", true),
        ] {
            assert_eq!(action(target, wiki), None, "{target}");
        }
        let mut bare = MarkdownExtension::new(true, Scale::Medium);
        assert_eq!(bare.link_action(&state, "target.md", false), None);
        // Against an index that covers only part of the workspace (the
        // listing is not read yet), an unknown target offers its paths to
        // try, as a CSV cell does; against the complete listing it is missing.
        let mut partial = MarkdownExtension::new(true, Scale::Medium);
        partial.references = Some(ReferenceContext {
            source: "notes/current.md".into(),
            index: std::sync::Arc::new(ReferenceIndex::new(documents)),
        });
        assert_eq!(
            partial.link_action(&state, "./Roadmap", false),
            Some(LinkAction::Workspace(vec![
                "notes/Roadmap".into(),
                "notes/Roadmap.md".into(),
                "notes/Roadmap.markdown".into(),
                "Roadmap".into(),
                "Roadmap.md".into(),
                "Roadmap.markdown".into(),
            ]))
        );
        assert_eq!(md.link_action(&state, "./Roadmap", false), None);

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
}
