//! One Rust entry point for the turn header and tool steps. Evaluate only
//! during export. A view names mounts, it never receives command or file data.
use crate::{Kind, View, validate::validate_activity};
use serde::{Deserialize, Serialize};

macro_rules! axis {
    ($name:ident { $($case:ident),+ }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
        pub enum $name { $($case),+ }
        impl $name { const ALL: &'static [Self] = &[$(Self::$case),+]; }
    };
}
axis!(ActivityKind {
    Timeline,
    Thinking,
    Read,
    Search,
    Command,
    Edit,
    Other
});
axis!(ActivityStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Stopped,
    Other
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityPart {
    Icon,
    Title,
    Summary,
    Status,
    Duration,
    DiffStats,
    Facts,
    Expand,
    Body,
    Ribbon,
}

/// Optional palette for the native timeline. Colors follow the semantic
/// lanes, so streaming and reordered runs keep their meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneColors {
    pub think: u32,
    pub explore: u32,
    pub run: u32,
    pub edit: u32,
    pub waiting: u32,
    pub output: u32,
}

pub struct Activity {
    kind: ActivityKind,
    status: ActivityStatus,
    dark: bool,
}
impl Activity {
    pub fn kind(&self) -> ActivityKind {
        self.kind
    }
    pub fn status(&self) -> ActivityStatus {
        self.status
    }
    pub fn is_dark(&self) -> bool {
        self.dark
    }
    pub fn default_view(&self) -> View {
        Kind::DefaultActivity.view()
    }
    pub fn icon(&self) -> View {
        Kind::ActivityPart(ActivityPart::Icon).view()
    }
    pub fn title(&self) -> View {
        Kind::ActivityPart(ActivityPart::Title).view()
    }
    /// The native subject (command, file, etc.) or summary. Falls back to
    /// the native title if the template omits title and no subject exists.
    pub fn summary(&self) -> View {
        Kind::ActivityPart(ActivityPart::Summary).view()
    }
    pub fn status_label(&self) -> View {
        Kind::ActivityPart(ActivityPart::Status).view()
    }
    pub fn duration(&self) -> View {
        Kind::ActivityPart(ActivityPart::Duration).view()
    }
    pub fn diff_stats(&self) -> View {
        Kind::ActivityPart(ActivityPart::DiffStats).view()
    }
    pub fn facts(&self) -> View {
        Kind::ActivityPart(ActivityPart::Facts).view()
    }
    pub fn expand_button(&self) -> View {
        Kind::ActivityPart(ActivityPart::Expand).view()
    }
    /// Optional first or last child of a column. Without it the native
    /// disclosure still opens below the header.
    pub fn body(&self) -> View {
        Kind::ActivityPart(ActivityPart::Body).view()
    }
    /// Only on Timeline. The host supplies segment lengths and lane colors.
    pub fn ribbon(&self) -> View {
        Kind::ActivityPart(ActivityPart::Ribbon).view()
    }
}

type Key = (ActivityKind, ActivityStatus);
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Variant {
    cases: Vec<Key>,
    view: View,
}

/// Identical layouts share one tree. Missing keys use the built-in rendering.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct ActivityLayouts(Vec<Variant>);

// Authors can write just a generic step row. Unless they return a timeline
// header (title, optional ribbon), the separate native summary stays intact.
fn step_mount(view: &View) -> bool {
    matches!(view.kind, Kind::ActivityPart(p) if !matches!(p, ActivityPart::Title | ActivityPart::Ribbon))
        || view.children.iter().any(step_mount)
}

impl ActivityLayouts {
    pub fn compile(dark: bool, view: impl Fn(&Activity) -> View) -> Result<Self, String> {
        let mut layouts = Self::default();
        for &kind in ActivityKind::ALL {
            for &status in ActivityStatus::ALL {
                if kind == ActivityKind::Timeline
                    && !matches!(status, ActivityStatus::Running | ActivityStatus::Completed)
                {
                    continue;
                }
                let tree = view(&Activity { kind, status, dark });
                if tree == Kind::DefaultActivity.view()
                    || (kind == ActivityKind::Timeline
                        && step_mount(&tree)
                        && !tree.has(&Kind::ActivityPart(ActivityPart::Ribbon)))
                {
                    continue;
                }
                if let Some(existing) = layouts.0.iter_mut().find(|v| v.view == tree) {
                    existing.cases.push((kind, status));
                } else {
                    layouts.0.push(Variant {
                        cases: vec![(kind, status)],
                        view: tree,
                    });
                }
            }
        }
        layouts.validate()?;
        Ok(layouts)
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut seen = std::collections::BTreeSet::new();
        let mut size = 0;
        for variant in &self.0 {
            if variant.cases.is_empty() {
                return Err("empty activity variant".into());
            }
            let mut timeline = false;
            let mut step = false;
            for &(kind, status) in &variant.cases {
                if !seen.insert((kind, status)) {
                    return Err("duplicate activity variant".into());
                }
                if kind == ActivityKind::Timeline {
                    if !matches!(status, ActivityStatus::Running | ActivityStatus::Completed) {
                        return Err("invalid timeline status".into());
                    }
                    timeline = true;
                } else {
                    step = true;
                }
            }
            size += validate_activity(&variant.view, timeline, step)?;
            if size > 512 {
                return Err("activity layout budget exceeded".into());
            }
        }
        Ok(())
    }

    pub fn get(&self, kind: ActivityKind, status: ActivityStatus) -> Option<&View> {
        self.0
            .iter()
            .find(|v| v.cases.contains(&(kind, status)))
            .map(|v| &v.view)
    }
    pub fn has_steps(&self) -> bool {
        self.0
            .iter()
            .any(|v| v.cases.iter().any(|(k, _)| *k != ActivityKind::Timeline))
    }
}
