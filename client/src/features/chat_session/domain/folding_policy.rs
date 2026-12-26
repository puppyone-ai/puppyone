//! Declarative product rules for folding consecutive settled tool steps into
//! quiet single-line summaries (`Explored`, `Ran N commands`).
//!
//! Tune thresholds or add new foldable buckets here without touching any
//! transcript or UI element rendering code.

/// Semantic bucket used by the folding state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoldBucket {
    /// Native read-only exploration (`list` / `read` / `search`).
    Explore,
    /// Shell commands (`bash` / `command`) — always treated as commands, never
    /// reclassified as exploration.
    Command,
}

/// Product-level folding thresholds for a tool group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldingPolicy {
    /// Minimum consecutive settled exploration steps (`list`/`read`/`search`)
    /// required to fold into one `Explored` row.
    pub explore_fold_min: usize,
    /// Minimum consecutive settled shell commands (`bash`/`command`) required
    /// to fold into one `Ran N commands` row.
    pub command_fold_min: usize,
    /// Active (`running` / `pending` / `in-progress`) steps never fold so live
    /// progress stays directly visible.
    pub never_fold_active: bool,
}

impl FoldingPolicy {
    /// Product default:
    /// - ≥ 2 consecutive settled exploration steps -> `Explored …`
    /// - ≥ 2 consecutive settled `bash` commands -> `Ran N commands`
    /// - Active steps never fold.
    pub const DEFAULT: Self = Self {
        explore_fold_min: 2,
        command_fold_min: 2,
        never_fold_active: true,
    };

    pub const fn min_for(self, bucket: FoldBucket) -> usize {
        match bucket {
            FoldBucket::Explore => self.explore_fold_min,
            FoldBucket::Command => self.command_fold_min,
        }
    }
}

/// Semantic kind and summary metrics of a folded group of consecutive steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepGroupKind {
    Explored {
        folders: usize,
        files: usize,
        searches: usize,
    },
    Commands {
        count: usize,
    },
}

impl StepGroupKind {
    /// Localized `(title, summary)` for this folded tool group (`Explored` /
    /// `2 files, 1 search` or `Ran` / `3 commands`), shared by desktop and
    /// mobile.
    pub fn title_and_summary(&self) -> (String, String) {
        use crate::localization::{Arg, format_number, t, tf};
        match *self {
            Self::Explored {
                folders,
                files,
                searches,
            } => {
                let items: Vec<String> = [
                    (folders > 0).then(|| {
                        tf(
                            "agent.toolStep.folders",
                            &[
                                ("count", Arg::Number(folders as i64)),
                                ("value", Arg::Text(format_number(folders as i64))),
                            ],
                        )
                    }),
                    (files > 0).then(|| {
                        tf(
                            "agent.toolStep.files",
                            &[
                                ("count", Arg::Number(files as i64)),
                                ("value", Arg::Text(format_number(files as i64))),
                            ],
                        )
                    }),
                    (searches > 0).then(|| {
                        tf(
                            "agent.toolStep.searches",
                            &[
                                ("count", Arg::Number(searches as i64)),
                                ("value", Arg::Text(format_number(searches as i64))),
                            ],
                        )
                    }),
                ]
                .into_iter()
                .flatten()
                .collect();
                (
                    t("agent.toolStep.explored").to_owned(),
                    items.join(t("agent.toolStep.listSep")),
                )
            }
            Self::Commands { count } => (
                t("agent.toolStep.command.done").to_owned(),
                tf(
                    "agent.toolStep.commands",
                    &[
                        ("count", Arg::Number(count as i64)),
                        ("value", Arg::Text(format_number(count as i64))),
                    ],
                ),
            ),
        }
    }
}
