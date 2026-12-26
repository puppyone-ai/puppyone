//! Host metadata takes precedence over an explicit MDX filename signal.
//! Document contents never participate in dialect selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MarkdownDialect {
    #[default]
    PuppyGfm,
    OpenKnowledgeMdx,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialectSource {
    Explicit,
    Extension,
    Fallback,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialectResolution {
    pub dialect: MarkdownDialect,
    pub source: DialectSource,
}
impl MarkdownDialect {
    pub fn from_host(value: &str) -> Option<Self> {
        match value {
            "puppy-gfm" => Some(Self::PuppyGfm),
            "openknowledge-mdx" => Some(Self::OpenKnowledgeMdx),
            _ => None,
        }
    }
    pub fn resolve(path: &str, explicit: Option<Self>) -> DialectResolution {
        if let Some(dialect) = explicit {
            return DialectResolution {
                dialect,
                source: DialectSource::Explicit,
            };
        }
        let name = path.trim().split(['?', '#']).next().unwrap_or_default();
        if name.to_ascii_lowercase().ends_with(".mdx") {
            DialectResolution {
                dialect: Self::OpenKnowledgeMdx,
                source: DialectSource::Extension,
            }
        } else {
            DialectResolution {
                dialect: Self::PuppyGfm,
                source: DialectSource::Fallback,
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/editor/unit/po_contracts/formats/markdown.rs"]
mod unit_tests;
