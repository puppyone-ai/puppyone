//! Linear-time GFM autolink literal scanner (`https://`, `http://`, `www.`,
//! and bare e-mail addresses), trimming trailing sentence punctuation.
use super::ast::Inline;

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Splits `text` into plain runs and GFM autolink literals in $O(N)$ time
/// with a zero-allocation fast path when no URL or e-mail markers appear.
pub(super) fn autolink(text: &str) -> Vec<Inline> {
    if text.is_empty() {
        return vec![];
    }
    let has_at = text.contains('@');
    let has_url_hint = text.contains("://")
        || text
            .as_bytes()
            .windows(4)
            .any(|w| w.eq_ignore_ascii_case(b"www."));
    if !has_at && !has_url_hint {
        return vec![Inline::Text(text.to_owned())];
    }
    let mut out = vec![];
    let mut cursor = 0usize;
    let mut plain_start = 0usize;
    let mut prev_char: Option<char> = None;
    while cursor < text.len() {
        let rest = &text[cursor..];
        let boundary = prev_char.is_none_or(|c| c.is_whitespace() || "*_~(".contains(c));
        if boundary {
            if has_url_hint {
                let scheme = ["https://", "http://", "www."]
                    .into_iter()
                    .find(|p| starts_with_ignore_ascii_case(rest, p));
                if let Some(prefix) = scheme
                    && let Some(len) = url_length(rest, prefix.len())
                {
                    if cursor > plain_start {
                        out.push(Inline::Text(text[plain_start..cursor].to_owned()));
                    }
                    let url = &rest[..len];
                    let href = if prefix == "www." {
                        format!("http://{url}")
                    } else {
                        url.to_owned()
                    };
                    out.push(Inline::Link(href, vec![Inline::Text(url.to_owned())]));
                    prev_char = url.chars().last();
                    cursor += len;
                    plain_start = cursor;
                    continue;
                }
            }
            if has_at && let Some(len) = email_length(rest) {
                if cursor > plain_start {
                    out.push(Inline::Text(text[plain_start..cursor].to_owned()));
                }
                let email = &rest[..len];
                out.push(Inline::Link(
                    format!("mailto:{email}"),
                    vec![Inline::Text(email.to_owned())],
                ));
                prev_char = email.chars().last();
                cursor += len;
                plain_start = cursor;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or_default();
        prev_char = Some(c);
        cursor += c.len_utf8();
    }
    if plain_start < text.len() {
        out.push(Inline::Text(text[plain_start..].to_owned()));
    }
    out
}

/// The length of an address starting `text` (its scheme or `www.` is
/// `prefix` bytes): a valid domain, then anything to whitespace or `<`,
/// without trailing punctuation or an unbalanced `)`.
fn url_length(text: &str, prefix: usize) -> Option<usize> {
    let end = text
        .find(|c: char| c.is_whitespace() || c == '<')
        .unwrap_or(text.len());
    let candidate = &text[..end];
    let domain_end = candidate[prefix..]
        .find(['/', '?', '#'])
        .map_or(candidate.len(), |i| prefix + i);
    let domain = &candidate[prefix..domain_end];
    let labels: Vec<&str> = domain
        .trim_end_matches(['.', ',', '?', '!', ':'])
        .split('.')
        .collect();
    let valid = !labels.is_empty()
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        })
        && labels.len() >= 2
        && labels.iter().rev().take(2).all(|l| !l.contains('_'));
    if !valid {
        return None;
    }
    let mut len = candidate.len();
    loop {
        let url = &candidate[..len];
        let last = url.chars().last()?;
        if "?!.,:*_~'\"".contains(last) {
            len -= last.len_utf8();
        } else if last == ')' && url.matches(')').count() > url.matches('(').count() {
            len -= 1;
        } else {
            break;
        }
    }
    (len > prefix).then_some(len)
}

/// The length of an e-mail address starting `text`.
fn email_length(text: &str) -> Option<usize> {
    let mut at = None;
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'@' {
            at = Some(index);
            break;
        }
        if !(byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+')) {
            return None;
        }
    }
    let at = at?;
    if at == 0 {
        return None;
    }
    let domain_len = text[at + 1..]
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        .count();
    let domain = text[at + 1..at + 1 + domain_len].trim_end_matches(['.', '-', '_']);
    let labels: Vec<&str> = domain.split('.').collect();
    (labels.len() >= 2 && labels.iter().all(|l| !l.is_empty()) && !domain.ends_with('_'))
        .then_some(at + 1 + domain.len())
}
