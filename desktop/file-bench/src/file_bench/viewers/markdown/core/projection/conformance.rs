//! View-independent conformance snapshot of compiled Markdown plans
//! (product `core/projection/markdownConformance.ts`).
//!
//! Editable and read-only panes share the same plan classification; only
//! interactive editing/reveal hooks differ at the view layer.
use super::super::plans::{Plan, Presentation};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConformanceSnapshot {
    pub live: bool,
    pub read_only: bool,
    pub block_embeds: usize,
    pub source_fallbacks: Vec<&'static str>,
}

impl ConformanceSnapshot {
    pub fn from_plans(plans: &[Plan], live: bool, read_only: bool) -> Self {
        let mut block_embeds = 0usize;
        let mut source_fallbacks = Vec::new();
        for plan in plans {
            match &plan.presentation {
                Presentation::BlockAtom(_) => block_embeds += 1,
                Presentation::SourceFallback { code } => source_fallbacks.push(*code),
                _ => {}
            }
        }
        Self {
            live,
            read_only,
            block_embeds,
            source_fallbacks,
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../../../tests/regression/editor/unit/po_file_bench/viewers/markdown/core/projection/conformance.rs"]
mod unit_tests;
