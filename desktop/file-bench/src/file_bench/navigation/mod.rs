//! Document references (editor/navigation/documentNavigation.ts): the
//! format-neutral recognition of a whole value as a link. Viewers submit the
//! raw value; external URLs are admitted only for http(s) with a host and no
//! credentials, or mailto; anything else that looks like a link is denied and
//! stays text. Workspace targets are resolved by the host.
use crate::file_bench::viewers::markdown::{find_links, find_wiki_links};

mod index;
pub use index::{Document, ReferenceContext, ReferenceIndex};
pub(crate) use index::{markdown_target, percent_decode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    Url,
    MarkdownLink,
    WikiLink,
    WorkspacePath,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Resolved,
    /// Not in the hydrated Explorer yet, with paths to try: the workbench
    /// can load a path its metadata has not seen
    /// (`resolveWorkspaceCandidatesOnOpen`).
    Unresolved,
    Ambiguous,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denial {
    ControlCharacter,
    Credentials,
    InvalidUrl,
    UnsafeProtocol,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reference {
    External {
        syntax: Syntax,
        raw: String,
        label: String,
        href: String,
    },
    Workspace {
        syntax: Syntax,
        raw: String,
        label: String,
        target: String,
        status: Status,
        path: Option<String>,
        candidates: Vec<String>,
    },
    Denied {
        syntax: Syntax,
        raw: String,
        label: String,
        reason: Denial,
    },
}

impl Reference {
    pub fn label(&self) -> &str {
        match self {
            Self::External { label, .. }
            | Self::Workspace { label, .. }
            | Self::Denied { label, .. } => label,
        }
    }
}

/// What the host knows about a workspace target
/// (`WorkspaceDocumentReferenceResolution`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolution {
    pub exists: bool,
    pub ambiguous: bool,
    pub path: Option<String>,
    pub candidates: Vec<String>,
}

/// An unresolved recognition (`ParsedReferenceIntent`).
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    External {
        syntax: Syntax,
        raw: String,
        label: String,
        href: String,
    },
    Workspace {
        syntax: Syntax,
        raw: String,
        label: String,
        target: String,
    },
    Denied {
        syntax: Syntax,
        raw: String,
        label: String,
        reason: Denial,
    },
}

/// `^[a-z][a-z0-9+.-]*:`.
fn has_scheme(value: &str) -> bool {
    value.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

/// `%00`–`%1f` and `%7f` escapes.
fn has_escaped_control(value: &str) -> bool {
    let b = value.as_bytes();
    b.windows(3).any(|w| {
        w[0] == b'%' && {
            let hex = std::str::from_utf8(&w[1..])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            hex.is_some_and(|v| v <= 0x1f || v == 0x7f)
        }
    })
}

/// `parseDocumentReferenceIntent`: full-value recognition only.
pub fn parse_intent(raw: &str) -> Option<Intent> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    if raw.chars().any(|c| (c as u32) <= 0x1f || c as u32 == 0x7f) || has_escaped_control(value) {
        return Some(Intent::Denied {
            syntax: Syntax::Url,
            raw: raw.into(),
            label: raw.into(),
            reason: Denial::ControlCharacter,
        });
    }
    if let Some(wiki) = find_wiki_links(value)
        .into_iter()
        .next()
        .filter(|t| t.range.start == 0 && t.range.end == value.len())
    {
        return Some(Intent::Workspace {
            syntax: Syntax::WikiLink,
            raw: raw.into(),
            label: value[wiki.visible.clone()].trim().to_owned(),
            target: wiki.target,
        });
    }
    if let Some(link) = find_links(value)
        .into_iter()
        .next()
        .filter(|t| t.range.start == 0 && t.range.end == value.len())
    {
        return Some(classify(
            raw,
            &value[link.label.clone()],
            &link.href,
            Syntax::MarkdownLink,
            true,
        ));
    }
    if value.starts_with("./")
        || value.starts_with("../")
        || value.starts_with(".\\")
        || value.starts_with("..\\")
        || value.starts_with('/')
        || value.starts_with('\\')
    {
        return Some(Intent::Workspace {
            syntax: Syntax::WorkspacePath,
            raw: raw.into(),
            label: value.into(),
            target: value.into(),
        });
    }
    if has_scheme(value) || value.starts_with("//") {
        return Some(classify(raw, value, value, Syntax::Url, false));
    }
    None
}

/// `classifyTarget`.
fn classify(
    raw: &str,
    label: &str,
    target: &str,
    syntax: Syntax,
    relative_is_workspace: bool,
) -> Intent {
    let denied = |reason| Intent::Denied {
        syntax,
        raw: raw.into(),
        label: label.into(),
        reason,
    };
    if !has_scheme(target) && !target.starts_with("//") {
        return if relative_is_workspace {
            Intent::Workspace {
                syntax,
                raw: raw.into(),
                label: label.into(),
                target: target.into(),
            }
        } else {
            denied(Denial::InvalidUrl)
        };
    }
    let Ok(url) = url::Url::parse(target) else {
        return denied(Denial::InvalidUrl);
    };
    match url.scheme() {
        "http" | "https" => {
            if !url.username().is_empty() || url.password().is_some() {
                return denied(Denial::Credentials);
            }
            if url.host_str().is_none_or(str::is_empty) {
                return denied(Denial::InvalidUrl);
            }
        }
        "mailto" => {
            if url.path().is_empty() {
                return denied(Denial::InvalidUrl);
            }
        }
        _ => return denied(Denial::UnsafeProtocol),
    }
    Intent::External {
        syntax,
        raw: raw.into(),
        label: label.into(),
        href: url.to_string(),
    }
}

/// The host's lookup of a workspace reference.
pub type Resolve = dyn Fn(&str) -> Option<Resolution>;

/// `resolveReference`: workspace intents take the host's resolution
/// (missing without one).
pub fn resolve(raw: &str, resolver: Option<&Resolve>) -> Option<Reference> {
    Some(match parse_intent(raw)? {
        Intent::External {
            syntax,
            raw,
            label,
            href,
        } => Reference::External {
            syntax,
            raw,
            label,
            href,
        },
        Intent::Denied {
            syntax,
            raw,
            label,
            reason,
        } => Reference::Denied {
            syntax,
            raw,
            label,
            reason,
        },
        Intent::Workspace {
            syntax,
            raw,
            label,
            target,
        } => {
            let resolution = resolver.and_then(|r| r(&target)).unwrap_or_default();
            let mut candidates: Vec<String> = resolution
                .path
                .iter()
                .cloned()
                .chain(resolution.candidates.iter().cloned())
                .filter(|p| !p.is_empty())
                .collect();
            let mut seen = std::collections::HashSet::new();
            candidates.retain(|p| seen.insert(p.clone()));
            let status = if resolution.ambiguous {
                Status::Ambiguous
            } else if resolution.exists && resolution.path.is_some() {
                Status::Resolved
            } else if !candidates.is_empty() {
                Status::Unresolved
            } else {
                Status::Missing
            };
            Reference::Workspace {
                syntax,
                raw,
                label,
                target,
                status,
                path: resolution.path,
                candidates,
            }
        }
    })
}

/// `canOpenReference` (given an opener): external links, and workspace
/// references with somewhere to go.
pub fn can_open(reference: &Reference) -> bool {
    match reference {
        Reference::External { .. } => true,
        Reference::Workspace {
            status, candidates, ..
        } => *status != Status::Missing && !candidates.is_empty(),
        Reference::Denied { .. } => false,
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/editor/unit/po_file_bench/navigation/mod.rs"]
mod unit_tests;
