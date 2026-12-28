//! Top-level asset previews on a computer.
//! Up to three non-dot regular files from a project's root directory are ranked
//! by preview priority (`html` → `md` → `csv` → `other`) and collated by name,
//! so a project folder on Home shows a sheet printed for each kind inside it.
use super::home_details_store::CachedFilePreview;
use crate::{cloud_access::projects::TreeEntry, model::Node};
use std::path::Path;

pub const MAX_PROJECT_PREVIEWS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PreviewKind {
    Html,
    Md,
    Csv,
    Other,
}

impl PreviewKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Md => "md",
            Self::Csv => "csv",
            Self::Other => "other",
        }
    }

    pub fn from_cached(kind: &str) -> Self {
        match kind {
            "html" => Self::Html,
            "md" => Self::Md,
            "csv" => Self::Csv,
            _ => Self::Other,
        }
    }

    pub fn from_name_and_type(name: &str, entry_type: Option<&str>) -> Self {
        let lower = name.to_ascii_lowercase();
        if entry_type == Some("html") || lower.ends_with(".html") || lower.ends_with(".htm") {
            return Self::Html;
        }
        if entry_type == Some("markdown")
            || lower.ends_with(".md")
            || lower.ends_with(".markdown")
            || lower.ends_with(".mdx")
        {
            return Self::Md;
        }
        if lower.ends_with(".csv") || lower.ends_with(".tsv") {
            return Self::Csv;
        }
        Self::Other
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectAssetPreview {
    pub name: String,
    pub kind: PreviewKind,
}

fn finish_previews(mut items: Vec<ProjectAssetPreview>) -> Vec<ProjectAssetPreview> {
    items.sort_by(|left, right| {
        left.kind
            .cmp(&right.kind)
            .then_with(|| collate(&left.name, &right.name))
    });
    items.truncate(MAX_PROJECT_PREVIEWS);
    items
}

/// Reads up to three top-level file previews from a local project root.
pub fn select_local_previews(root: &Path) -> Vec<ProjectAssetPreview> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let items = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            if name.is_empty() || name.starts_with('.') {
                return None;
            }
            let is_file = entry
                .file_type()
                .ok()
                .and_then(|ft| {
                    if ft.is_dir() {
                        Some(false)
                    } else if ft.is_file() {
                        Some(true)
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| entry.path().is_file());
            if !is_file {
                return None;
            }
            Some(ProjectAssetPreview {
                kind: PreviewKind::from_name_and_type(&name, None),
                name,
            })
        })
        .collect();
    finish_previews(items)
}

/// Selects up to three top-level file previews from `listCloudRoot` entries.
pub fn select_cloud_previews(entries: &[TreeEntry]) -> Vec<ProjectAssetPreview> {
    let items = entries
        .iter()
        .filter(|entry| {
            !entry.name.is_empty()
                && !entry.name.starts_with('.')
                && !matches!(entry.kind.as_str(), "folder" | "dir" | "directory")
        })
        .map(|entry| ProjectAssetPreview {
            name: entry.name.clone(),
            kind: PreviewKind::from_name_and_type(&entry.name, Some(entry.kind.as_str())),
        })
        .collect();
    finish_previews(items)
}

/// Selects up to three top-level file previews from an already-loaded Explorer
/// root node list (used for zero-cost write-through to the Home SWR cache).
pub fn select_node_previews(nodes: &[Node]) -> Vec<ProjectAssetPreview> {
    let items = nodes
        .iter()
        .filter(|n| !n.folder && !n.name.is_empty() && !n.name.starts_with('.'))
        .map(|n| ProjectAssetPreview {
            name: n.name.clone(),
            kind: PreviewKind::from_name_and_type(&n.name, None),
        })
        .collect();
    finish_previews(items)
}

pub fn to_cached(items: &[ProjectAssetPreview]) -> Vec<CachedFilePreview> {
    items
        .iter()
        .map(|item| CachedFilePreview {
            name: item.name.clone(),
            kind: item.kind.as_str().to_owned(),
        })
        .collect()
}

pub fn from_cached(items: &[CachedFilePreview]) -> Vec<ProjectAssetPreview> {
    items
        .iter()
        .map(|item| ProjectAssetPreview {
            name: item.name.clone(),
            kind: PreviewKind::from_cached(&item.kind),
        })
        .collect()
}

/// `Intl.Collator(locale, {numeric: true, sensitivity: "base"})`: case and
/// accents fold, digit runs compare by value.
pub fn collate(a: &str, b: &str) -> std::cmp::Ordering {
    use unicode_normalization::UnicodeNormalization as _;
    let fold = |s: &str| -> Vec<char> {
        s.nfkd()
            .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (a, b) = (fold(a), fold(b));
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let run = |s: &[char], mut k: usize| {
                let start = k;
                while k < s.len() && s[k].is_ascii_digit() {
                    k += 1;
                }
                (s[start..k].iter().collect::<String>(), k)
            };
            let ((x, ni), (y, nj)) = (run(&a, i), run(&b, j));
            let (x, y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
            let order = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if order != std::cmp::Ordering::Equal {
                return order;
            }
            (i, j) = (ni, nj);
            continue;
        }
        let order = a[i].cmp(&b[j]);
        if order != std::cmp::Ordering::Equal {
            return order;
        }
        i += 1;
        j += 1;
    }
    (a.len() - i).cmp(&(b.len() - j))
}

#[cfg(test)]
#[path = "../../../../tests/regression/workbench/integration/po_client/application/account/home_previews.rs"]
mod integration_tests;
