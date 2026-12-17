//! Rendered Markdown link interaction policy
//! (product `core/state/markdownLinkInteraction.ts`).
use super::{model::find_links, references::resolve_reference, wiki::find_wiki_links};
use crate::file_bench::{
    viewers::markdown::{
        core::syntax::{Kind, Syntax},
        platform::brokers::link::safe_href,
    },
    navigation::{self, ReferenceContext},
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
    let target = target.trim();
    let key = format!("{}:{target}", if wiki { "wiki" } else { "href" });
    Some(LinkActivation {
        key,
        action: resolve_link_action(references, target, wiki, &mut heading_position)?,
        label: element.content.clone()?,
    })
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
        let resolved = resolve_reference(context, &href, wiki)?;
        if !resolved.exists {
            return None;
        }
        if !wiki
            && resolved.path.as_deref() == Some(&context.source)
            && let Some((_, fragment)) = navigation::markdown_target(&href)?.split_once('#')
            && !fragment.is_empty()
        {
            LinkAction::Position(heading_position(fragment)?)
        } else {
            LinkAction::Workspace(resolved.candidates)
        }
    };
    Some(action)
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/core/links/interaction.rs"]
mod unit_tests;
