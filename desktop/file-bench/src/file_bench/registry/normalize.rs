//! `normalizeContent`: what a viewer shows in place of the raw text. The
//! working copy keeps the raw text until the person edits; only then is the
//! shown (normalized) text what gets saved (`EditorDocumentHost`).

/// The viewer's normalization of `text`, when it changes anything.
pub fn normalize(viewer: &str, text: &str) -> Option<String> {
    match viewer {
        "json" => format_json(text).filter(|shown| shown != text),
        _ => None,
    }
}

/// `formatJson`: `JSON.stringify(JSON.parse(text), null, 2)` for valid JSON;
/// blank or invalid text (JSON Lines included) stays as it is. Tokens are
/// kept as written (key order, number spelling and string escapes), so only
/// the layout changes.
pub fn format_json(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;
    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth));
    };
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push('"');
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '{' | '[' => {
                let close = if c == '{' { '}' } else { ']' };
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                if chars.peek() == Some(&close) {
                    chars.next();
                    out.push(c);
                    out.push(close);
                } else {
                    out.push(c);
                    depth += 1;
                    newline(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                newline(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(',');
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/editor/unit/po_file_bench/registry/normalize.rs"]
mod unit_tests;
