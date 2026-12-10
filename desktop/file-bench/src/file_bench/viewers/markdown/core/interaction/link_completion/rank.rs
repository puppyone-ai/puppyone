//! Fuzzy matching and the order of file suggestions: how well the query
//! matches the file name (a prefix, then a word start, then anywhere, then
//! scattered letters), then the path; Markdown before tables before other
//! files; then the closer folder to the document being edited.
use crate::file_bench::navigation::Document;

/// How a query matched a text: a lower tier is a better match, and within
/// a tier a lower score (where it matched, how spread out).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Match {
    pub tier: u8,
    pub score: usize,
}

/// A prefix of the text.
pub const PREFIX: u8 = 0;
/// The start of a word inside it (after a space, `-`, `_`, `.`, `/`, or a
/// lower-to-upper case change).
pub const WORD: u8 = 1;
/// Anywhere inside it.
pub const INSIDE: u8 = 2;
/// Its letters in order, with others between.
pub const SCATTERED: u8 = 3;
/// The file's path (a folder name), inside or scattered.
pub const PATH: u8 = 4;

/// Lowercase characters, each marked when a word starts there (so case is
/// ignored however a character lowercases, and CJK text matches by
/// character).
fn folded(text: &str) -> Vec<(char, bool)> {
    let mut out = Vec::with_capacity(text.len());
    let mut previous: Option<char> = None;
    for c in text.chars() {
        let start = match previous {
            None => true,
            Some(p) => {
                matches!(p, ' ' | '-' | '_' | '.' | '/' | '(' | '[')
                    || p.is_lowercase() && c.is_uppercase()
            }
        };
        for (i, lower) in c.to_lowercase().enumerate() {
            out.push((lower, start && i == 0));
        }
        previous = Some(c);
    }
    out
}

/// The query, folded for matching.
pub fn query(text: &str) -> Vec<char> {
    text.trim().chars().flat_map(char::to_lowercase).collect()
}

/// How `query` (already [`query`]-folded) matches `text`.
pub fn matches(text: &str, query: &[char]) -> Option<Match> {
    if query.is_empty() {
        return Some(Match {
            tier: PREFIX,
            score: 0,
        });
    }
    let text = folded(text);
    let at = |p: usize| text[p..].iter().zip(query).all(|((c, _), q)| c == q);
    let mut inside = None;
    for p in 0..=text.len().saturating_sub(query.len()) {
        if text.len() < query.len() || !at(p) {
            continue;
        }
        if p == 0 {
            return Some(Match {
                tier: PREFIX,
                score: 0,
            });
        }
        if text[p].1 {
            return Some(Match {
                tier: WORD,
                score: p,
            });
        }
        inside.get_or_insert(p);
    }
    if let Some(p) = inside {
        return Some(Match {
            tier: INSIDE,
            score: p,
        });
    }
    // Scattered: the earliest in-order occurrence of each query character.
    let mut next = query.iter().peekable();
    let (mut first, mut last) = (None, 0);
    for (i, (c, _)) in text.iter().enumerate() {
        if next.peek() == Some(&c) {
            next.next();
            first.get_or_insert(i);
            last = i;
        }
    }
    (next.peek().is_none()).then(|| Match {
        tier: SCATTERED,
        score: last - first.unwrap_or(0),
    })
}

/// A file's kind in the list's order: Markdown, tables, then the rest.
pub fn category(name: &str) -> u8 {
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "md" | "markdown" | "mdx" => 0,
        "csv" | "tsv" => 1,
        _ => 2,
    }
}

/// The folder a workspace path is in (`""` at the root).
pub fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// A file's displayed name.
pub fn name(document: &Document) -> &str {
    if document.name.is_empty() {
        document.path.rsplit('/').next().unwrap_or(&document.path)
    } else {
        &document.name
    }
}

/// How many folders apart two folders are (up to the shared one and down).
fn distance(from: &str, to: &str) -> usize {
    let parts = |f: &'_ str| -> Vec<String> {
        f.split('/')
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let (from, to) = (parts(from), parts(to));
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    from.len() - shared + to.len() - shared
}

/// The best `limit` files for `query`, best first; `source` (the document
/// being edited) is left out.
pub fn files<'a>(
    documents: &'a [Document],
    source: &str,
    query: &str,
    limit: usize,
) -> Vec<&'a Document> {
    let query = self::query(query);
    let here = folder(source);
    let mut ranked: Vec<_> = documents
        .iter()
        .filter(|d| !d.path.eq_ignore_ascii_case(source))
        .filter_map(|d| {
            let name = name(d);
            let found = matches(name, &query).or_else(|| {
                matches(&d.path, &query).map(|m| Match {
                    tier: PATH,
                    score: m.tier as usize * 1000 + m.score,
                })
            })?;
            let key = (
                found.tier,
                category(name),
                found.score,
                distance(here, folder(&d.path)),
                name.chars().count(),
                name.to_lowercase(),
                d.path.to_lowercase(),
            );
            Some((key, d))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0));
    ranked.into_iter().take(limit).map(|(_, d)| d).collect()
}
