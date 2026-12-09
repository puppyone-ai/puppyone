//! Comment toggling (`@codemirror/commands` `toggleComment` /
//! `toggleBlockComment`): line comments over the selected lines, falling back
//! to a block comment around them for languages without line comments, and a
//! block comment around the selection.
use crate::file_bench::engines::text::{
    change::{Assoc, Change, ChangeSet},
    selection::Selection,
    state::{EditorState, Transaction, UserEvent},
};
use std::ops::Range;

/// A language's comment syntax (`commentTokens` language data).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentTokens {
    pub line: Option<&'static str>,
    pub block: Option<(&'static str, &'static str)>,
}

impl CommentTokens {
    pub const C: Self = Self {
        line: Some("//"),
        block: Some(("/*", "*/")),
    };
    pub const HASH: Self = Self {
        line: Some("#"),
        block: None,
    };
    pub const BLOCK_C: Self = Self {
        line: None,
        block: Some(("/*", "*/")),
    };
    pub const MARKUP: Self = Self {
        line: None,
        block: Some(("<!--", "-->")),
    };
    pub const SQL: Self = Self {
        line: Some("--"),
        block: Some(("/*", "*/")),
    };
    pub const LUA: Self = Self {
        line: Some("--"),
        block: Some(("--[[", "]]")),
    };
}

/// The lines the selection covers; a range ending at a line start leaves that
/// line out (`selectedLineBlocks`).
fn selected_lines(state: &EditorState) -> Range<usize> {
    let doc = &state.doc;
    let sel = state.selection;
    let first = doc.line_index(sel.from());
    let mut last = doc.line_index(sel.to());
    if !sel.is_empty() && last > first && sel.to() == doc.line_range(last).start {
        last -= 1;
    }
    first..last + 1
}

fn mapped(selection: Selection, changes: &ChangeSet) -> Selection {
    Selection::range(
        changes.map(selection.anchor, Assoc::After),
        changes.map(selection.head, Assoc::After),
    )
}

/// `toggleComment`: comment or uncomment the selected lines.
pub fn toggle_line_comment(state: &EditorState, tokens: CommentTokens) -> Option<Transaction> {
    let Some(token) = tokens.line else {
        // No line comments: a block comment around the whole lines.
        let doc = &state.doc;
        let lines = selected_lines(state);
        let range = doc.line_range(lines.start).start..doc.line_range(lines.end - 1).end;
        return toggle_block_comment_in(state, tokens, range);
    };
    let doc = &state.doc;
    // (line start, indentation width, text after the indentation)
    let lines: Vec<(usize, usize, String)> = selected_lines(state)
        .map(|line| {
            let range = doc.line_range(line);
            let text = doc.slice_cow(range.clone());
            let indent = text.len() - text.trim_start_matches([' ', '\t']).len();
            (range.start, indent, text[indent..].to_owned())
        })
        .collect();
    let content: Vec<_> = lines.iter().filter(|l| !l.2.is_empty()).collect();
    let commented = !content.is_empty() && content.iter().all(|l| l.2.starts_with(token));
    let changes = if commented {
        content
            .iter()
            .map(|(start, indent, text)| {
                let after = &text[token.len()..];
                let space = usize::from(after.starts_with(' '));
                let from = start + indent;
                Change {
                    range: from..from + token.len() + space,
                    insert: String::new(),
                }
            })
            .collect()
    } else {
        // Insert at the shallowest indentation, so the comment markers line up;
        // a lone blank line is commented too.
        let targets: Vec<_> = if content.is_empty() {
            lines.iter().take(1).collect()
        } else {
            content
        };
        let column = targets.iter().map(|l| l.1).min().unwrap_or(0);
        targets
            .iter()
            .map(|(start, _, _)| Change {
                range: start + column..start + column,
                insert: format!("{token} "),
            })
            .collect()
    };
    let changes = ChangeSet::new(changes);
    let selection = mapped(state.selection, &changes);
    Some(Transaction::edit(
        changes,
        Some(selection),
        UserEvent::Command,
    ))
}

/// `toggleBlockComment`: comment or uncomment the selection.
pub fn toggle_block_comment(state: &EditorState, tokens: CommentTokens) -> Option<Transaction> {
    toggle_block_comment_in(state, tokens, state.selection.as_range())
}

fn toggle_block_comment_in(
    state: &EditorState,
    tokens: CommentTokens,
    range: Range<usize>,
) -> Option<Transaction> {
    let (open, close) = tokens.block?;
    let doc = &state.doc;
    let text = doc.slice_cow(range.clone());
    // The comment's markers inside the range, or around it; a space next to a
    // marker belongs to it.
    let inner =
        text.len() >= open.len() + close.len() && text.starts_with(open) && text.ends_with(close);
    let markers = if inner {
        let space_after = text[open.len()..].starts_with(' ');
        let space_before = text[..text.len() - close.len()].ends_with(' ')
            && text.len() > open.len() + close.len() + usize::from(space_after);
        Some((
            range.start..range.start + open.len() + usize::from(space_after),
            range.end - close.len() - usize::from(space_before)..range.end,
        ))
    } else {
        let before =
            doc.slice_cow(doc.clamp(range.start.saturating_sub(open.len() + 1))..range.start);
        let after =
            doc.slice_cow(range.end..doc.clamp((range.end + close.len() + 1).min(doc.len())));
        let open_at = if before.ends_with(&format!("{open} ")) {
            Some(open.len() + 1)
        } else if before.ends_with(open) {
            Some(open.len())
        } else {
            None
        };
        let close_at = if after.starts_with(&format!(" {close}")) {
            Some(close.len() + 1)
        } else if after.starts_with(close) {
            Some(close.len())
        } else {
            None
        };
        open_at
            .zip(close_at)
            .map(|(o, c)| (range.start - o..range.start, range.end..range.end + c))
    };
    let sel = state.selection;
    if let Some((opening, closing)) = markers {
        let changes = ChangeSet::new(vec![
            Change {
                range: opening,
                insert: String::new(),
            },
            Change {
                range: closing,
                insert: String::new(),
            },
        ]);
        let selection = mapped(sel, &changes);
        return Some(Transaction::edit(
            changes,
            Some(selection),
            UserEvent::Command,
        ));
    }
    let lead = format!("{open} ");
    let changes = ChangeSet::new(vec![
        Change {
            range: range.start..range.start,
            insert: lead.clone(),
        },
        Change {
            range: range.end..range.end,
            insert: format!(" {close}"),
        },
    ]);
    // The selection keeps covering its text, between the new markers.
    let place = |offset: usize| {
        if offset < range.start {
            offset
        } else if offset <= range.end {
            offset + lead.len()
        } else {
            offset + lead.len() + close.len() + 1
        }
    };
    let selection = Selection::range(place(sel.anchor), place(sel.head));
    Some(Transaction::edit(
        changes,
        Some(selection),
        UserEvent::Command,
    ))
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn run(
        text: &str,
        anchor: usize,
        head: usize,
        command: impl Fn(&EditorState) -> Option<Transaction>,
    ) -> (String, usize, usize) {
        let mut state = EditorState::new(text);
        state.selection = Selection::range(anchor, head);
        if let Some(tr) = command(&state) {
            state.apply(tr);
        }
        (
            state.doc.as_str().to_owned(),
            state.selection.anchor,
            state.selection.head,
        )
    }

    #[test]
    fn toggles_line_comments_at_the_shallowest_indentation() {
        let line = |s: &EditorState| toggle_line_comment(s, CommentTokens::C);
        let code = "fn a() {\n    b();\n\n    c();\n}";
        let commented = run(code, 13, 24, line);
        assert_eq!(commented.0, "fn a() {\n    // b();\n\n    // c();\n}");
        assert_eq!(run(&commented.0, 16, 30, line).0, code);
        // Mixed lines comment as a whole; a lone caret comments its line.
        assert_eq!(
            run("// a\nb", 0, 6, line).0,
            "// // a\n// b",
            "an uncommented line comments every line"
        );
        assert_eq!(
            run("x = 1", 2, 2, |s| toggle_line_comment(
                s,
                CommentTokens::HASH
            ))
            .0,
            "# x = 1"
        );
        assert_eq!(
            run("#x", 0, 0, |s| toggle_line_comment(s, CommentTokens::HASH)).0,
            "x"
        );
    }

    #[test]
    fn languages_without_line_comments_wrap_the_lines() {
        let markup = |s: &EditorState| toggle_line_comment(s, CommentTokens::MARKUP);
        let wrapped = run("<p>hi</p>", 3, 3, markup);
        assert_eq!(wrapped.0, "<!-- <p>hi</p> -->");
        assert_eq!(run(&wrapped.0, 8, 8, markup).0, "<p>hi</p>");
    }

    #[test]
    fn toggles_block_comments_around_the_selection() {
        let block = |s: &EditorState| toggle_block_comment(s, CommentTokens::C);
        let wrapped = run("let x = 1;", 8, 9, block);
        assert_eq!(wrapped, ("let x = /* 1 */;".into(), 11, 12));
        // The markers around the selection, or inside it, come off again.
        assert_eq!(run(&wrapped.0, 11, 12, block).0, "let x = 1;");
        assert_eq!(run(&wrapped.0, 8, 15, block).0, "let x = 1;");
        // A caret gets an empty comment with the caret inside.
        assert_eq!(run("a", 1, 1, block), ("a/*  */".into(), 4, 4));
        assert!(toggle_block_comment(&EditorState::new("x"), CommentTokens::HASH).is_none());
    }
}
