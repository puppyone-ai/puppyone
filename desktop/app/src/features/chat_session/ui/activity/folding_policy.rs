//! Declarative product rules for folding a tool group's adjacent steps into
//! quiet single-line summaries: `N steps · Running …` while work is
//! unfinished, then `Explored …` or `N steps done` once it settles.
//!
//! Tune thresholds here without touching any transcript or UI element
//! rendering code.

/// Product-level folding thresholds for a tool group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldingPolicy {
    /// Minimum adjacent settled steps, all exploration (`list` / `read` /
    /// `search`), that read as one `Explored` line.
    pub explore_fold_min: usize,
    /// Minimum adjacent settled steps of any kind that read as one
    /// `N steps done` line.
    pub settled_fold_min: usize,
}

impl FoldingPolicy {
    /// Product default:
    /// - a run with unfinished work -> one `N steps · {verb} {target}` line
    /// - ≥ 4 settled exploration steps -> `Explored …`
    /// - ≥ 2 settled steps -> `N steps done`
    /// - failures and user waits always keep their own line.
    pub const DEFAULT: Self = Self {
        explore_fold_min: 4,
        settled_fold_min: 2,
    };
}

/// Semantic kind and summary metrics of a folded run of adjacent steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepGroupKind {
    /// A run with at least one unfinished step; its line names the count
    /// and the latest unfinished step.
    Working { steps: usize },
    Explored {
        folders: usize,
        files: usize,
        searches: usize,
    },
    Settled { steps: usize },
}
