//! What a tab's content is to the AgentBench (`lib/workbench/types.ts`): the
//! generic chrome reads an item's snapshot, saved form and close decision
//! and hosts its view; the contribution that made the item (the Agent chat,
//! the terminal) owns its runtime.
use super::AgentBench;
use super::layout::Id;
use super::persistence::RetainedItem;
use futures_util::future::LocalBoxFuture;
use gpui::{AnyElement, AnyView, App, Context, Rgba, Subscription, Window};

/// `AuxiliaryWorkbenchContribution.kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Chat,
    Terminal,
    Panel,
}

impl ItemKind {
    /// `maximumItems`: 8 Agent Chats, 32 terminals and 32 panels per project.
    pub fn maximum_items(self) -> usize {
        match self {
            Self::Chat => 8,
            Self::Terminal | Self::Panel => 32,
        }
    }

    /// `minimumSize`: a chat 280×260, a terminal `terminalLeafMinimumSize`
    /// 188×196.
    pub fn minimum_size(self) -> (f32, f32) {
        match self {
            Self::Chat => (280., 260.),
            Self::Terminal | Self::Panel => (188., 196.),
        }
    }
}

/// `AuxiliaryWorkbenchItemSnapshot.status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemStatus {
    Idle,
    Starting,
    Running,
    Exited,
    Error,
}

/// `AuxiliaryWorkbenchItemSnapshot`: what the tab, its overflow row and the
/// History exclusions show of an item.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemSnapshot {
    pub title: String,
    pub accessible_label: String,
    pub detail: Option<String>,
    /// The product mark the generic status shows.
    pub icon_key: Option<String>,
    pub status: ItemStatus,
    pub running: bool,
    /// The item waits for the user: an approval or a question.
    pub waiting: bool,
    /// `title` is the item's own (a chat's, once it has one), not a stand-in
    /// such as its Agent's name while it loads.
    pub own_title: bool,
    /// The feature-owned native resource (an Agent session), never part of
    /// the topology.
    pub resource_id: Option<String>,
}

/// `AuxiliaryWorkbenchCloseDecision`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDecision {
    Close,
    /// A busy item asks first.
    Confirm,
    /// The item cannot go yet; the dialog only keeps it.
    Blocked,
}

/// `AuxiliaryWorkbenchCloseDialogCopy`.
pub struct CloseCopy {
    pub title: String,
    pub detail: &'static str,
    pub action: &'static str,
    /// `{ kind: "blocked" }`: only "Keep … open".
    pub blocked: bool,
}

/// The only session data a panel can display. Each visible chat contributes
/// at most one status, with pending user input taking precedence.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct CardActivity {
    pub running: usize,
    pub waiting: usize,
}
impl CardActivity {
    pub(super) fn observe(&mut self, running: bool, waiting: bool) {
        if waiting {
            self.waiting += 1;
        } else if running {
            self.running += 1;
        }
    }
}

/// A tab's content, as its contribution provides it.
pub trait AgentBenchItem {
    fn kind(&self) -> ItemKind;
    fn snapshot(&self, cx: &App) -> ItemSnapshot;
    /// The item's content view.
    fn view(&self) -> AnyView;
    fn set_card_activity(&self, _counts: CardActivity, _cx: &mut App) {}
    fn composing(&self, _window: &mut Window, _cx: &mut App) -> bool {
        false
    }
    fn set_skin(&self, _skin: std::sync::Arc<crate::features::ui_templates::Skin>, _cx: &mut App) {}
    /// `renderStatus`: the item's own status mark instead of the generic one
    /// drawn from the snapshot.
    fn status_mark(&self, _tab: Id, _color: Rgba, _cx: &App) -> Option<AnyElement> {
        None
    }
    /// What the project's saved workbench keeps of the item.
    fn retained(&self, cx: &App) -> RetainedItem;
    /// `close.decide`.
    fn close_decision(&self, cx: &App) -> CloseDecision;
    /// The dialog of a `Confirm` (or, `blocked`, a `Blocked`) decision.
    fn close_copy(&self, blocked: bool, title: String) -> CloseCopy;
    /// `close.commit`: `None` releases the item with its tab; otherwise the
    /// tab goes once the future reports the release.
    fn commit_close(&self) -> Option<LocalBoxFuture<'static, bool>> {
        None
    }
    /// `presentation`: whether the tab is shown, and whether it is the shown
    /// tab of the active group.
    fn set_presentation(
        &self,
        _presented: bool,
        _command_target: bool,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
    /// Focus the item's primary input (e.g. a chat composer) when revealed.
    fn focus(&self, _window: &mut Window, _cx: &mut App) {}
    /// Whether the item's process ended (a terminal's) and can start again.
    fn restartable(&self, _cx: &App) -> bool {
        false
    }
    /// A [`restartable`](Self::restartable) item starts its process again in
    /// place. Returns whether it did.
    fn restart(&self, _cx: &mut App) -> bool {
        false
    }
    /// `onPresentationChange` and the item's host requests: the AgentBench
    /// redraws when the item changes.
    fn watch(&self, cx: &mut Context<AgentBench>) -> Subscription;
}
