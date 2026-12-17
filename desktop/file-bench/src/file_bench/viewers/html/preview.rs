//! `getHtmlPreviewPolicy(…, interactive)` and `buildHtmlPreviewDocument`
//! (`viewers/html/HtmlPreviewFrame.tsx`): the document Interact shows.
//!
//! The page runs scripts, but it never reads the granted folder from
//! script. Its document has an opaque origin, from the `sandbox` directive in
//! [`INTERACTIVE_HEADER`]; the product sends the same directive on its
//! projected document. Its `connect-src` admits only `https:`. The native
//! host sends that header on every response, so a page that navigates to
//! another HTML file in the folder is held to the same policy.
use crate::platform::webview::{LOCAL_SCHEME, SCHEME};

/// The product's interactive policy. `puppyone-preview:` is the native
/// resource scheme beside `puppyone-local:`.
macro_rules! interactive_csp {
    () => {
        "default-src 'none'; \
        script-src 'unsafe-inline' https: puppyone-preview: puppyone-local:; \
        style-src 'unsafe-inline' https: puppyone-preview: puppyone-local:; \
        img-src data: blob: https: puppyone-preview: puppyone-local:; \
        media-src data: blob: https: puppyone-preview: puppyone-local:; \
        font-src data: https: puppyone-preview: puppyone-local:; \
        connect-src https:; object-src 'none'; frame-src 'none'; \
        base-uri https: puppyone-preview: puppyone-local:; form-action https:"
    };
}
pub const INTERACTIVE_CSP: &str = interactive_csp!();
/// Response header for every Interact response: the policy plus the opaque
/// sandbox (`local-file-protocol.mjs`, document projections).
pub const INTERACTIVE_HEADER: &str = concat!(
    interactive_csp!(),
    "; sandbox allow-downloads allow-forms allow-modals allow-popups \
    allow-popups-to-escape-sandbox allow-scripts"
);

/// `readHtmlBaseHref`: the page's own `<base href>`, which its links are
/// resolved against (never the private resource URL it is served from).
pub fn base_href(raw: &str) -> Option<String> {
    scan(raw).original_base
}

/// `buildHtmlPreviewDocument`: `<base>` and `<meta http-equiv=refresh>`
/// leave the page; `csp` (the interactive or the offline policy), a `<base>`
/// for the resolved resource folder with `target="_self"` and `extra` lead
/// its head, ahead of the page's own policy, which therefore never has to
/// admit them. `base` is the folder relative resources resolve against.
pub fn interactive_document(raw: &str, base: &str, csp: &str, extra: &str) -> String {
    let Scan {
        out,
        head_end,
        html_end,
        original_base,
    } = scan(raw);
    let resolved = match original_base {
        Some(href) => url::Url::parse(base)
            .and_then(|b| b.join(href.trim()))
            .ok()
            .filter(|u| {
                matches!(u.scheme(), "https") || [SCHEME, LOCAL_SCHEME].contains(&u.scheme())
            })
            .map(String::from),
        None => Some(base.to_owned()),
    };
    let base_tag = match resolved {
        Some(href) => format!(
            "<base href=\"{}\" target=\"_self\">",
            escape_attribute(&href)
        ),
        None => "<base target=\"_self\">".to_owned(),
    };
    let lead = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"{}\">{base_tag}{extra}",
        escape_attribute(csp)
    );
    match head_end.or(html_end) {
        Some(at) => format!("{}{lead}{}", &out[..at], &out[at..]),
        None => format!("{lead}{out}"),
    }
}

/// The page without its `<base>` and refresh, where its head and html
/// start tags end, and the first `<base href>` it had.
struct Scan {
    out: String,
    head_end: Option<usize>,
    html_end: Option<usize>,
    original_base: Option<String>,
}
fn scan(raw: &str) -> Scan {
    let mut original_base = None;
    let mut out = String::with_capacity(raw.len() + 512);
    let mut head_end = None;
    let mut html_end = None;
    let mut rest = raw;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tag = &rest[at..];
        // Comments and raw-text elements hold no tags.
        if let Some(body) = tag.strip_prefix("<!--") {
            let end = body.find("-->").map_or(tag.len(), |e| e + 7);
            out.push_str(&tag[..end]);
            advance(&mut rest, at + end);
            continue;
        }
        let Some((name, end)) = open_tag(tag) else {
            out.push('<');
            advance(&mut rest, at + 1);
            continue;
        };
        let source = &tag[..end];
        match name.as_str() {
            "base" => {
                original_base = original_base.or_else(|| attribute(source, "href"));
                advance(&mut rest, at + end);
                continue;
            }
            "meta"
                if attribute(source, "http-equiv")
                    .is_some_and(|v| v.eq_ignore_ascii_case("refresh")) =>
            {
                advance(&mut rest, at + end);
                continue;
            }
            _ => {}
        }
        out.push_str(source);
        match name.as_str() {
            "head" if head_end.is_none() => head_end = Some(out.len()),
            "html" if html_end.is_none() => html_end = Some(out.len()),
            "script" | "style" | "textarea" | "title" => {
                let close = format!("</{name}");
                let body = &tag[end..];
                let stop = find_ignore_case(body, &close).unwrap_or(body.len());
                out.push_str(&body[..stop]);
                advance(&mut rest, at + end + stop);
                continue;
            }
            _ => {}
        }
        advance(&mut rest, at + end);
    }
    out.push_str(rest);
    Scan {
        out,
        head_end,
        html_end,
        original_base,
    }
}

fn advance(rest: &mut &str, by: usize) {
    *rest = &rest[by..];
}

/// `<name …>` at the start of `tag`: its lower-case name and length, with
/// quoted attribute values allowed to hold `>`.
fn open_tag(tag: &str) -> Option<(String, usize)> {
    let body = tag.strip_prefix('<')?;
    let name: String = body
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut quote = None;
    for (i, c) in body.char_indices().skip(name.len()) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some((name.to_ascii_lowercase(), i + 2)),
            _ => {}
        }
    }
    None
}

/// An attribute's value in a start tag (unquoted, single or double quoted).
fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let inner = tag.trim_start_matches('<').trim_end_matches('>');
    let mut chars = inner.char_indices().peekable();
    // Skip the tag name.
    while chars
        .peek()
        .is_some_and(|(_, c)| !c.is_whitespace() && *c != '/')
    {
        chars.next();
    }
    loop {
        while chars
            .peek()
            .is_some_and(|(_, c)| c.is_whitespace() || *c == '/')
        {
            chars.next();
        }
        let start = chars.peek()?.0;
        while chars
            .peek()
            .is_some_and(|(_, c)| !c.is_whitespace() && !matches!(c, '=' | '/'))
        {
            chars.next();
        }
        let name = &inner[start..chars.peek().map_or(inner.len(), |(i, _)| *i)];
        while chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
            chars.next();
        }
        let value = if chars.peek().is_some_and(|(_, c)| *c == '=') {
            chars.next();
            while chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
                chars.next();
            }
            match chars.peek().map(|(_, c)| *c) {
                Some(q @ ('"' | '\'')) => {
                    chars.next();
                    let from = chars.peek().map_or(inner.len(), |(i, _)| *i);
                    let mut to = inner.len();
                    for (i, c) in chars.by_ref() {
                        if c == q {
                            to = i;
                            break;
                        }
                    }
                    inner[from..to].to_owned()
                }
                _ => {
                    let from = chars.peek().map_or(inner.len(), |(i, _)| *i);
                    while chars.peek().is_some_and(|(_, c)| !c.is_whitespace()) {
                        chars.next();
                    }
                    inner[from..chars.peek().map_or(inner.len(), |(i, _)| *i)].to_owned()
                }
            }
        } else {
            String::new()
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value);
        }
        if name.is_empty() {
            return None;
        }
    }
}

fn find_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .to_ascii_lowercase()
        .find(&needle.to_ascii_lowercase())
}

fn escape_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/unit/po_file_bench/viewers/html/preview.rs"]
mod unit_tests;
