//! Preserve the spelling of the delimiters for selection and plain-text clients.
use pulldown_cmark::{Event, Parser};

pub(super) fn delimited(event: Event<'_>) -> Event<'_> {
    match event {
        Event::InlineMath(tex) => Event::InlineMath(format!("${tex}$").into()),
        Event::DisplayMath(tex) => Event::DisplayMath(format!("$${tex}$$").into()),
        other => other,
    }
}

/// CommonMark presents `\(` and `\[` as escaped punctuation. Only join
/// paired escapes inside one text container. Replacing them in the original
/// Markdown would also rewrite examples in code and link destinations.
pub(super) fn with_brackets<'a>(text: &'a str, parser: Parser<'a>) -> Vec<Event<'a>> {
    let mut events = Vec::new();
    let mut open = None;
    for (event, range) in parser.into_offset_iter() {
        match &event {
            Event::Text(value) => {
                let Some(start) = range.start.checked_sub(1) else {
                    events.push(event);
                    continue;
                };
                // An escaped delimiter starts its own Text event, with the
                // leading backslash excluded from the parser's offset range.
                if text.as_bytes()[start] == b'\\'
                    && text.as_bytes().get(range.start) == value.as_bytes().first()
                {
                    match value.as_bytes().first() {
                        Some(b'(') => open = Some((start, events.len(), b')')),
                        Some(b'[') => open = Some((start, events.len(), b']')),
                        Some(&ch) if open.is_some_and(|(_, _, close)| close == ch) => {
                            let (from, index, _) = open.take().unwrap();
                            let raw = &text[from..range.start + 1];
                            events.truncate(index);
                            events.push(if ch == b']' {
                                Event::DisplayMath(raw.into())
                            } else {
                                Event::InlineMath(raw.into())
                            });
                            if value.len() > 1 {
                                events.push(Event::Text(value[1..].to_owned().into()));
                            }
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            Event::SoftBreak | Event::HardBreak if matches!(open, Some((_, _, b']'))) => {}
            _ => open = None,
        }
        events.push(delimited(event));
    }
    events
}
