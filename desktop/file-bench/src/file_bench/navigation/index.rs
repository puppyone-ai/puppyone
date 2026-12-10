//! Metadata half of `markdownLinkGraph.ts`. The host supplies workspace
//! metadata — its bounded background listing ([`super::WorkspaceFiles`])
//! merged with the hydrated Explorer tree — never disk paths.
use super::Resolution;
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct Document {
    pub path: String,
    pub name: String,
}

#[derive(Debug)]
pub struct ReferenceIndex {
    documents: Vec<Document>,
    paths: HashMap<String, usize>,
    titles: HashMap<String, Vec<usize>>,
    /// Built from the workspace's complete listing: a target it does not
    /// know is missing, not merely unseen, so it offers no paths to try.
    complete: bool,
}

#[derive(Clone, Debug)]
pub struct ReferenceContext {
    pub source: String,
    pub index: Arc<ReferenceIndex>,
}
impl PartialEq for ReferenceContext {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source && Arc::ptr_eq(&self.index, &other.index)
    }
}
impl ReferenceContext {
    pub fn resolve(&self, target: &str) -> Resolution {
        self.index.resolve(&self.source, target)
    }
    pub fn markdown(&self, href: &str) -> Option<Resolution> {
        Some(self.resolve(&markdown_target(href)?))
    }
}

/// A Markdown link href as a reference target, whatever viewer hosts the
/// link: [`markdown_target`]'s decoding (no query, `%20` decoded), and a
/// fragment-only href (`#Intro`) as this document's fragment.
pub(crate) fn markdown_reference_target(href: &str) -> Option<String> {
    let value = href.trim();
    if let Some(fragment) = value.strip_prefix('#') {
        let fragment = decode(fragment);
        return (!fragment.is_empty()).then(|| format!("#{fragment}"));
    }
    markdown_target(value)
}

/// The fragment a reference target names (`Note#Intro`, `data.csv#row=3`).
pub fn target_fragment(target: &str) -> Option<&str> {
    target
        .split_once('#')
        .map(|(_, fragment)| fragment.trim())
        .filter(|fragment| !fragment.is_empty())
}

/// The graph normalizes hrefs differently from whole CSV reference values.
pub(crate) fn markdown_target(href: &str) -> Option<String> {
    let value = href.trim();
    if value.is_empty()
        || value.starts_with('#')
        || super::has_scheme(value)
        || value.starts_with("//")
    {
        return None;
    }
    // A URL's query comes before its fragment (`a.md?x=1#Intro`): the
    // fragment stays, the query goes.
    let (path, heading) = value.split_once('#').unwrap_or((value, ""));
    let path = path.split('?').next().unwrap_or(path);
    let path = decode(path);
    let heading = decode(heading);
    if path.is_empty() && heading.is_empty() {
        return None;
    }
    Some(if heading.is_empty() {
        path
    } else {
        format!("{path}#{heading}")
    })
}

impl ReferenceIndex {
    /// An index over part of the workspace (the hydrated Explorer tree): a
    /// target it does not know still offers the paths it could be.
    pub fn new(documents: Vec<Document>) -> Self {
        Self::build(documents, false)
    }

    /// An index over the workspace's complete listing: a target it does
    /// not know is missing.
    pub fn complete(documents: Vec<Document>) -> Self {
        Self::build(documents, true)
    }

    fn build(documents: Vec<Document>, complete: bool) -> Self {
        // JS localeCompare uses Unicode collation, not Rust's byte ordering.
        // Root ICU collation matches the product's default en-US oracle.
        let collator = icu_collator::Collator::try_new(Default::default(), Default::default())
            .expect("compiled ICU collation data");
        let mut order: Vec<_> = (0..documents.len()).collect();
        order.sort_by(|&a, &b| collator.compare(&documents[a].path, &documents[b].path));
        let mut paths = HashMap::new();
        let mut titles: HashMap<String, Vec<usize>> = HashMap::new();
        for i in order {
            let document = &documents[i];
            let path = normalize(&document.path).to_lowercase();
            paths.insert(path.clone(), i);
            paths.insert(strip_extension(&path).to_owned(), i);
            let name = if document.name.is_empty() {
                basename(&document.path)
            } else {
                &document.name
            };
            titles
                .entry(normalize(strip_extension(name)).to_lowercase())
                .or_default()
                .push(i);
        }
        Self {
            documents,
            paths,
            titles,
            complete,
        }
    }

    /// This index with `extra` documents (files the Explorer shows that the
    /// listing has not seen yet, such as one just created), without
    /// re-sorting the documents it already has.
    pub fn extended(&self, mut extra: Vec<Document>) -> Self {
        let collator = icu_collator::Collator::try_new(Default::default(), Default::default())
            .expect("compiled ICU collation data");
        extra.sort_by(|a, b| collator.compare(&a.path, &b.path));
        let mut next = Self {
            documents: self.documents.clone(),
            paths: self.paths.clone(),
            titles: self.titles.clone(),
            complete: self.complete,
        };
        for document in extra {
            let i = next.documents.len();
            let path = normalize(&document.path).to_lowercase();
            if next.paths.contains_key(&path) {
                continue;
            }
            next.paths.insert(path.clone(), i);
            next.paths
                .entry(strip_extension(&path).to_owned())
                .or_insert(i);
            let name = if document.name.is_empty() {
                basename(&document.path)
            } else {
                &document.name
            };
            next.titles
                .entry(normalize(strip_extension(name)).to_lowercase())
                .or_default()
                .push(i);
            next.documents.push(document);
        }
        next
    }

    /// Every document the index knows, in the order it was given.
    pub fn documents(&self) -> &[Document] {
        &self.documents
    }

    /// Whether the index covers the whole workspace.
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// Same metadata means no new context/cache invalidation on disclosure.
    pub fn matches(&self, documents: &[Document]) -> bool {
        self.documents == documents
    }

    pub fn resolve(&self, source: &str, target: &str) -> Resolution {
        let (path, heading) = target.split_once('#').unwrap_or((target, ""));
        let raw = path.trim();
        // This index is scoped to a single Workspace Folder. Qualified resource
        // URIs require the multi-root router and must never become local paths.
        if super::has_scheme(raw) {
            return Resolution::default();
        }
        let path = normalize(raw);
        // Deliberately preserve the TS source lookup's case behavior.
        let source_document = self.paths.get(&normalize(source)).copied();
        let folder = parent(source_document.map_or(source, |i| &self.documents[i].path));
        let resolved = |i: usize, ambiguous| Resolution {
            exists: true,
            ambiguous,
            path: Some(self.documents[i].path.clone()),
            candidates: vec![self.documents[i].path.clone()],
        };
        if path.is_empty()
            && !heading.trim().is_empty()
            && let Some(i) = source_document
        {
            return resolved(i, false);
        }
        for candidate in candidates(raw, folder, false) {
            if let Some(&i) = self.paths.get(&candidate) {
                return resolved(i, false);
            }
        }
        // A target naming its extension (`notes.pdf`) only matches that file,
        // never a same-titled document of another type (`notes.md`).
        let named = basename(&path);
        let titled = self
            .titles
            .get(&normalize(strip_extension(named)).to_lowercase())
            .map(|matches| {
                matches
                    .iter()
                    .copied()
                    .filter(|&i| {
                        !has_extension(named) || {
                            let document = &self.documents[i];
                            let name = if document.name.is_empty() {
                                basename(&document.path)
                            } else {
                                &document.name
                            };
                            name.to_lowercase() == named.to_lowercase()
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .filter(|matches| !matches.is_empty());
        if let Some(matches) = titled {
            // Stable document order breaks ties, exactly as the sorted TS graph.
            let (_, &i) = matches
                .iter()
                .enumerate()
                .max_by_key(|&(rank, &i)| {
                    (
                        proximity(&self.documents[i].path, folder),
                        std::cmp::Reverse(rank),
                    )
                })
                .unwrap();
            return resolved(i, matches.len() > 1);
        }
        if self.complete {
            return Resolution::default();
        }
        Resolution {
            candidates: candidates(raw, folder, true),
            ..Resolution::default()
        }
    }
}

fn proximity(path: &str, folder: &str) -> usize {
    if folder.is_empty() {
        return 0;
    }
    path.split('/')
        .zip(folder.split('/'))
        .take_while(|(a, b)| a == b)
        .count()
}
fn has_extension(path: &str) -> bool {
    strip_extension(basename(path)).len() < basename(path).len()
}
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}
fn strip_extension(path: &str) -> &str {
    match path.rsplit_once('.') {
        Some((base, extension)) if !extension.is_empty() && !extension.contains('/') => base,
        _ => path,
    }
}
fn normalize(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}
fn candidates(raw: &str, folder: &str, navigation: bool) -> Vec<String> {
    if raw.is_empty() {
        return Vec::new();
    }
    let mut bases = Vec::new();
    if !raw.starts_with('/') && !folder.is_empty() {
        bases.push(normalize(&format!("{folder}/{raw}")));
    }
    bases.push(normalize(raw));
    let mut result: Vec<String> = Vec::new();
    for path in bases {
        if path.is_empty() {
            continue;
        }
        let stem = strip_extension(&path);
        // A path naming its extension is exact: `notes.pdf` never also tries
        // `notes`, which the index keys to every same-named file (`notes.md`).
        let mut variants = vec![path.clone()];
        if !has_extension(&path) {
            variants.extend([format!("{path}.md"), format!("{path}.markdown")]);
        }
        if navigation {
            variants.push(stem.into());
        }
        for variant in variants {
            let variant = normalize(&variant);
            if !variant.is_empty()
                && !result
                    .iter()
                    .any(|v| v.to_lowercase() == variant.to_lowercase())
            {
                result.push(if navigation {
                    variant
                } else {
                    variant.to_lowercase()
                });
            }
        }
    }
    result
}

/// decodeURIComponent: malformed escapes/UTF-8 preserve the entire input.
pub(crate) fn decode(value: &str) -> String {
    let normalized = value.replace('\\', "/").trim().to_owned();
    percent_decode(&normalized)
}

pub(crate) fn percent_decode(value: &str) -> String {
    let normalized = value.to_owned();
    let mut bytes = Vec::new();
    let mut input = normalized.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let Some(a) = input.next().and_then(|b| (b as char).to_digit(16)) else {
                return normalized;
            };
            let Some(b) = input.next().and_then(|b| (b as char).to_digit(16)) else {
                return normalized;
            };
            bytes.push((a * 16 + b) as u8);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).unwrap_or(normalized)
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    #[test]
    fn actual_ts_workspace_reference_resolutions() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../../fixtures/editor/navigation.json")).unwrap();
        for graph in fixture["graphs"].as_array().unwrap() {
            let index = Arc::new(ReferenceIndex::new(
                serde_json::from_value(graph["documents"].clone()).unwrap(),
            ));
            for case in graph["cases"].as_array().unwrap() {
                let context = ReferenceContext {
                    source: case["source"].as_str().unwrap().into(),
                    index: index.clone(),
                };
                let target = case["target"].as_str().unwrap();
                let result = if case["kind"] == "wiki" {
                    Some(context.resolve(target))
                } else {
                    context.markdown(target)
                };
                let actual = result.map(|r| serde_json::json!({"exists":r.exists,"ambiguous":r.ambiguous,"path":r.path,"candidates":r.candidates}));
                assert_eq!(
                    serde_json::to_value(actual).unwrap(),
                    case["expected"],
                    "{case}"
                );
            }
        }
    }
    /// The same name in several folders opens the one sharing the longest
    /// folder prefix with the linking document (marked ambiguous).
    #[test]
    fn ambiguous_titles_open_the_nearest_match() {
        let index = ReferenceIndex::complete(
            ["a/Spec.md", "b/c/Spec.md", "b/Spec.md"]
                .map(|path| Document {
                    path: path.into(),
                    name: "Spec.md".into(),
                })
                .to_vec(),
        );
        for (source, nearest) in [
            ("b/c/d/note.md", "b/c/Spec.md"),
            ("a/x/note.md", "a/Spec.md"),
            // No shared folder: the first in path order.
            ("z/note.md", "a/Spec.md"),
        ] {
            let found = index.resolve(source, "spec");
            assert!(found.exists && found.ambiguous, "{source}");
            assert_eq!(found.path.as_deref(), Some(nearest), "{source}");
            assert_eq!(found.candidates, [nearest], "{source}");
        }
        // A path (or a sibling) is never ambiguous.
        assert!(!index.resolve("a/note.md", "/b/Spec.md").ambiguous);
        assert!(!index.resolve("b/note.md", "Spec").ambiguous);
    }

    /// A note and its source share a title (`x.md` beside `原文/x.pdf`):
    /// `[[x.pdf]]` opens the PDF, never the note itself through `x`.
    #[test]
    fn a_named_extension_matches_only_that_file() {
        let note = "[原料]/散/摆脱学生思维-方法篇.md";
        let pdf = "[原料]/原文/摆脱学生思维-方法篇.pdf";
        let index = ReferenceIndex::complete(
            [note, pdf]
                .map(|path| Document {
                    path: path.into(),
                    name: basename(path).into(),
                })
                .to_vec(),
        );
        for target in ["摆脱学生思维-方法篇.pdf", "../原文/摆脱学生思维-方法篇.pdf"] {
            let found = index.resolve(note, target);
            assert_eq!(found.path.as_deref(), Some(pdf), "{target}");
            assert!(!found.ambiguous, "{target}");
        }
        // Without an extension the title still finds the nearest file.
        assert_eq!(
            index.resolve(note, "摆脱学生思维-方法篇").path.as_deref(),
            Some(note)
        );
        // An extension no file has is missing, not a same-titled file.
        assert_eq!(index.resolve(note, "摆脱学生思维-方法篇.csv"), Resolution::default());
    }

    #[test]
    fn qualified_resources_never_fall_back_to_local_paths() {
        let index = ReferenceIndex::new(vec![Document {
            path: "puppyone-local:/foreign/note.md".into(),
            name: "note.md".into(),
        }]);
        assert_eq!(
            index.resolve("source.md", "puppyone-local://foreign/note.md"),
            Resolution::default()
        );
    }
}
