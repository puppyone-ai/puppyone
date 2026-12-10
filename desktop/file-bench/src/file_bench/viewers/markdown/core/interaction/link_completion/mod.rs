//! Link completion's model (the `addons::link_completion` popup's port):
//! what to suggest while a link target is typed, and the edit accepting a
//! suggestion makes.
//!
//! - After `[[` (outside code), the workspace's files ranked by
//!   [`rank::files`]; accepting writes the shortest wiki target that opens
//!   the file ([`target::wiki_target`]) and closes the link.
//! - After `[[target#`, the target's headings (this document's own as they
//!   are now, another's from the workspace's backlink index) or a table's
//!   columns (`row=1&col=<Header>`); `[[#` is this document.
//! - After `[label](` the same files as destinations relative to this
//!   document, and after `#` headings as slugs.
pub mod rank;
pub mod target;
pub mod trigger;
#[cfg(test)]
#[path = "tests.rs"]
mod unit_tests;

pub use trigger::{Form, Trigger, detect};

use crate::file_bench::{
    engines::text::{buffer::Buffer, state::EditorState},
    navigation::{CompletionContext, ReferenceContext, backlinks::SourceFormat},
    viewers::markdown::core::{links::outline_headings, syntax::Syntax},
};
use std::ops::Range;

/// The most suggestions shown.
pub const LIMIT: usize = 50;

/// What the suggestions are drawn from.
#[derive(Clone, Copy, Default)]
pub struct Sources<'a> {
    pub references: Option<&'a ReferenceContext>,
    pub completion: Option<&'a CompletionContext>,
}

/// What a suggestion is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A workspace file: its name and the folder it is in (`""` at the
    /// workspace root).
    File { name: String, folder: String },
    /// A heading at `level` (1–6).
    Heading { level: u8 },
    /// A table column.
    Column,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub kind: Kind,
    /// What the row says.
    pub label: String,
    /// What accepting it writes in place of the typed target (or fragment).
    pub insert: String,
}

/// The open suggestion list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub trigger: Trigger,
    pub suggestions: Vec<Suggestion>,
    /// The file icon theme file rows are drawn with.
    pub icon_theme: String,
}

/// The suggestions for the caret of `state`, if it is typing a link target
/// and anything matches.
pub fn model(state: &EditorState, syntax: &Syntax, sources: Sources<'_>) -> Option<Model> {
    let selection = state.selection;
    if !selection.is_empty() {
        return None;
    }
    let trigger = detect(&state.doc, selection.head)?;
    if trigger::in_code(&state.doc, syntax, &trigger) {
        return None;
    }
    let suggestions = match trigger.fragment() {
        None => files(&trigger, sources),
        Some((document, query)) => fragments(state, syntax, &trigger, document, query, sources),
    };
    (!suggestions.is_empty()).then(|| Model {
        trigger,
        suggestions,
        icon_theme: sources
            .completion
            .map(|c| c.icon_theme.clone())
            .unwrap_or_default(),
    })
}

fn files(trigger: &Trigger, sources: Sources<'_>) -> Vec<Suggestion> {
    let Some(references) = sources.references else {
        return Vec::new();
    };
    let documents = references.index.documents();
    let ranked = rank::files(documents, &references.source, &trigger.typed, LIMIT);
    let titles = match trigger.form {
        Form::Wiki => target::titles(documents),
        Form::Link => Default::default(),
    };
    ranked
        .into_iter()
        .map(|document| {
            let name = rank::name(document).to_owned();
            let insert = match trigger.form {
                Form::Wiki => target::wiki_target(references, &titles, document),
                Form::Link => target::relative_href(&references.source, &document.path),
            };
            Suggestion {
                label: name.clone(),
                kind: Kind::File {
                    name,
                    folder: rank::folder(&document.path).to_owned(),
                },
                insert,
            }
        })
        .collect()
}

/// The document a typed target names: `None` for this document (an empty
/// target, or one naming it), `Some(None)` for none.
fn named_document(
    trigger: &Trigger,
    document: &str,
    sources: Sources<'_>,
) -> Option<Option<String>> {
    if document.trim().is_empty() {
        return None;
    }
    let Some(references) = sources.references else {
        return Some(None);
    };
    let resolution = match trigger.form {
        Form::Wiki => Some(references.resolve(document)),
        Form::Link => references.markdown(document),
    };
    match resolution.filter(|r| r.exists).and_then(|r| r.path) {
        Some(path) if path == references.source => None,
        found => Some(found),
    }
}

fn fragments(
    state: &EditorState,
    syntax: &Syntax,
    trigger: &Trigger,
    document: &str,
    query: &str,
    sources: Sources<'_>,
) -> Vec<Suggestion> {
    let query = rank::query(query);
    let path = match named_document(trigger, document, sources) {
        None => None,
        Some(Some(path)) => Some(path),
        Some(None) => return Vec::new(),
    };
    let outlines = sources.completion.and_then(|c| c.outlines.as_deref());
    let mut found: Vec<(rank::Match, usize, Suggestion)> = Vec::new();
    let mut offer = |label: String, kind: Kind, insert: String| {
        if let Some(m) = rank::matches(&label, &query) {
            let order = found.len();
            found.push((
                m,
                order,
                Suggestion {
                    kind,
                    label,
                    insert,
                },
            ));
        }
    };
    if let Some(path) = path.as_deref()
        && SourceFormat::of(path) == Some(SourceFormat::Csv)
    {
        for column in outlines
            .and_then(|o| o.column_anchors(path))
            .unwrap_or_default()
        {
            let insert = match trigger.form {
                Form::Wiki => column.fragment,
                Form::Link => target::link_fragment(&column.fragment),
            };
            offer(column.name, Kind::Column, insert);
        }
    } else {
        let headings = match path.as_deref() {
            None => outline_headings(&state.doc, syntax),
            Some(path) => outlines
                .and_then(|o| o.headings(path))
                .map(<[_]>::to_vec)
                .unwrap_or_default(),
        };
        for key in target::heading_keys(&headings) {
            let insert = match trigger.form {
                Form::Wiki => key.wiki,
                Form::Link => key.slug,
            };
            offer(key.text, Kind::Heading { level: key.level }, insert);
        }
    }
    // Better matches first; headings stay in document order within a tier.
    found.sort_by_key(|(m, order, _)| (m.tier, *order));
    found
        .into_iter()
        .take(LIMIT)
        .map(|(_, _, suggestion)| suggestion)
        .collect()
}

/// The edit accepting `suggestion` makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    /// The caret afterwards: after the link's closing.
    pub caret: usize,
}

/// Replace the typed target (or fragment) and whatever of it follows the
/// caret with `suggestion`, keeping a fragment or alias that follows; the
/// link's closing `]]` / `)` is written when it is missing.
pub fn accept(doc: &Buffer, trigger: &Trigger, suggestion: &Suggestion) -> Edit {
    let line_end = doc.line_range(doc.line_index(trigger.caret)).end;
    let after = doc.slice_cow(trigger.caret..line_end);
    let closing = trigger.form.closing();
    // What follows the caret inside the link, when the link is closed.
    let closed = match trigger.form {
        Form::Wiki => after
            .find("]]")
            .filter(|&c| !after[..c].contains("[["))
            .map(|c| &after[..c]),
        Form::Link => {
            let end = after
                .find(|c: char| c == ')' || c.is_whitespace())
                .unwrap_or(after.len());
            after[end..].starts_with(')').then(|| &after[..end])
        }
    };
    let fragment = trigger.fragment_start();
    let stops: &[char] = match (trigger.form, fragment) {
        (Form::Wiki, None) => &['#', '|'],
        (Form::Wiki, Some(_)) => &['|'],
        (Form::Link, None) => &['#'],
        (Form::Link, Some(_)) => &[],
    };
    let from = fragment.unwrap_or(trigger.start);
    match closed {
        Some(inside) => {
            let part = inside.find(stops).unwrap_or(inside.len());
            Edit {
                range: from..trigger.caret + part,
                text: suggestion.insert.clone(),
                caret: from + suggestion.insert.len() + (inside.len() - part) + closing.len(),
            }
        }
        None => {
            let text = format!("{}{closing}", suggestion.insert);
            Edit {
                range: from..trigger.caret,
                caret: from + text.len(),
                text,
            }
        }
    }
}

/// The model for a state (`boundaries::link_completion` over the pipeline's
/// parse and the document's configuration).
pub type CompletionProvider = std::rc::Rc<dyn Fn(&EditorState) -> Option<std::rc::Rc<Model>>>;

/// The list's metrics: 30px rows inside 4px padding and a 1px border, at
/// most 360px wide and 320px tall, 4px from the caret's row and kept 6px
/// inside the pane.
pub const ROW: f32 = 30.;
pub const PADDING: f32 = 4.;
pub const WIDTH: f32 = 360.;
pub const MAX_HEIGHT: f32 = 320.;
const GAP: f32 = 4.;
const MARGIN: f32 = 6.;

/// The list's height for `rows` rows.
pub fn height(rows: usize) -> f32 {
    (rows as f32 * ROW + 2. * (PADDING + 1.)).min(MAX_HEIGHT)
}

/// Where the list goes for a caret row (`x`, `top`, `bottom`) in a pane
/// `pane_width` × `pane_height`: its left, top, width and height. Below
/// the row, or above it when there is more room there; shortened to the
/// room it has; `None` when the pane has no room for one row.
pub fn place(
    (x, top, bottom): (f32, f32, f32),
    (pane_width, pane_height): (f32, f32),
    rows: usize,
) -> Option<(f32, f32, f32, f32)> {
    let width = WIDTH.min(pane_width - 2. * MARGIN);
    let wanted = height(rows);
    let below = pane_height - MARGIN - (bottom + GAP);
    let above = top - GAP - MARGIN;
    let down = below >= wanted || below >= above;
    let height = wanted.min(if down { below } else { above });
    if width < 120. || height < ROW + 2. * (PADDING + 1.) {
        return None;
    }
    let left = (x - PADDING).clamp(MARGIN, (pane_width - width - MARGIN).max(MARGIN));
    let y = if down {
        bottom + GAP
    } else {
        top - GAP - height
    };
    Some((left, y, width, height))
}
