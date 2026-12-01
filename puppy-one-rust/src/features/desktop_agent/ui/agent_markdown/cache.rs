//! Bounded `blake3`-keyed Markdown AST cache and streaming fence normalizer.
use super::ast::Block;
use super::parse::parse;
use crate::features::desktop_agent::domain::agent_stream_presentation::{
    OpenMarkdownFence, advance_open_markdown_fence,
};
use std::{borrow::Cow, cell::RefCell, collections::HashMap, sync::Arc};

const PARSED_CACHE_CAP: usize = 256;

#[derive(Clone)]
pub(super) struct CachedMarkdown {
    pub(super) blocks: Arc<Vec<Block>>,
    pub(super) open_fence: bool,
}

thread_local! {
    static PARSED_CACHE: RefCell<HashMap<(blake3::Hash, usize), CachedMarkdown>> =
        RefCell::new(HashMap::new());
}

fn is_partial_closing_fence(line: &str, open: &OpenMarkdownFence) -> bool {
    let trimmed = line.trim_end();
    let leading_spaces = trimmed.bytes().take_while(|b| *b == b' ').count();
    if leading_spaces > 3 {
        return false;
    }
    let rest = &trimmed[leading_spaces..];
    !rest.is_empty() && rest.len() < open.length && rest.chars().all(|c| c == open.marker)
}

/// Normalizes an in-flight streaming Markdown string so partial closing fences
/// at EOF (like a lone `` ` `` or `` `` ``) do not flash as extra code lines,
/// and reports whether the trailing fence is still unclosed.
fn prepare_streaming_source(text: &str) -> (Cow<'_, str>, bool) {
    let mut open: Option<OpenMarkdownFence> = None;
    for line in text.split('\n') {
        open = advance_open_markdown_fence(open, line);
    }
    let Some(open) = open else {
        return (Cow::Borrowed(text), false);
    };
    if let Some((prefix, last)) = text.rsplit_once('\n') {
        if is_partial_closing_fence(last, &open) {
            return (Cow::Borrowed(prefix), true);
        }
    } else if is_partial_closing_fence(text, &open) {
        return (Cow::Borrowed(""), true);
    }
    (Cow::Borrowed(text), true)
}

/// Parses `text` once per unique `(streaming, content)` pair, reusing cached
/// AST blocks across scroll, selection, and unrelated redraws.
pub(super) fn cached_parse(text: &str, streaming: bool) -> CachedMarkdown {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&[u8::from(streaming)]);
    hasher.update(text.as_bytes());
    let key = (hasher.finalize(), text.len());
    PARSED_CACHE.with_borrow_mut(|cache| {
        if let Some(entry) = cache.get(&key) {
            return entry.clone();
        }
        if cache.len() >= PARSED_CACHE_CAP {
            cache.clear();
        }
        let (source, open_fence) = if streaming {
            prepare_streaming_source(text)
        } else {
            (Cow::Borrowed(text), false)
        };
        let entry = CachedMarkdown {
            blocks: Arc::new(parse(&source)),
            open_fence,
        };
        cache.insert(key, entry.clone());
        entry
    })
}
