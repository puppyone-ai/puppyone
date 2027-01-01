//! How a session stands, one state at a time. An Agent conversation and a terminal each
//! have their own states; they never share one set of switches ("running"
//! meant an Agent at work for a conversation but a live process for a terminal, so
//! an idle shell could not close).
use crate::features::agent_bench::{GlobalTab, ItemKind, ItemStatus, RetainedItem};
use po_client::application::computers::session_status::RemoteSessionState;

/// P3 reports a thread, not a Run. Retire only a hint already observed when
/// the direct session finished. Never compare these counters to Channel 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RemoteObservation {
    pub version: (u64, u64),
    pub state: RemoteSessionState,
}

impl RemoteObservation {
    pub fn after(self, retired: Option<(u64, u64)>) -> Option<RemoteSessionState> {
        use RemoteSessionState::*;
        if matches!(self.state, Running | NeedsApproval | NeedsAnswer)
            && retired.is_some_and(|version| self.version <= version)
        {
            return None;
        }
        Some(self.state)
    }
}

/// An Agent conversation's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentState {
    /// Opened, its first message not sent: the composer only, never listed
    /// or saved.
    Draft,
    /// Its Agent is at work.
    Working,
    /// Its Agent waits for the user: an approval or a question.
    Waiting,
    Idle,
    /// Its Agent could not start or broke off; it can retry.
    Failed,
}

/// A terminal's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalState {
    Starting,
    /// At its prompt: it closes without asking.
    Idle,
    /// A command (or the Agent CLI in it) runs: closing asks first.
    Busy,
    /// Its process ended; it can restart.
    Exited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Panel,
    Agent(AgentState),
    Terminal(TerminalState),
}

impl State {
    /// How the session in `tab` stands.
    pub fn of(tab: &GlobalTab) -> Self {
        match tab.kind {
            Some(ItemKind::Panel) => Self::Panel,
            None => Self::Agent(AgentState::Draft),
            Some(ItemKind::Chat) => Self::Agent(if tab.waiting {
                AgentState::Waiting
            } else if tab.running {
                AgentState::Working
            } else if tab.status == Some(ItemStatus::Error) {
                AgentState::Failed
            } else {
                AgentState::Idle
            }),
            Some(ItemKind::Terminal) => Self::Terminal(match tab.status {
                None | Some(ItemStatus::Starting) => TerminalState::Starting,
                Some(ItemStatus::Exited | ItemStatus::Error) => TerminalState::Exited,
                _ if tab.running => TerminalState::Busy,
                _ => TerminalState::Idle,
            }),
        }
    }

    /// A saved session reopening.
    pub fn reopening(item: &RetainedItem) -> Self {
        match item {
            RetainedItem::Terminal { .. } => Self::Terminal(TerminalState::Starting),
            RetainedItem::Chat { .. } => Self::Agent(AgentState::Idle),
            RetainedItem::Panel { .. } => Self::Panel,
            RetainedItem::Launcher => Self::Agent(AgentState::Draft),
        }
    }

    /// Doing something closing it would cut off.
    pub fn busy(self) -> bool {
        matches!(
            self,
            Self::Agent(AgentState::Working | AgentState::Waiting)
                | Self::Terminal(TerminalState::Busy)
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Terminal(_))
    }

    pub fn is_draft(self) -> bool {
        self == Self::Agent(AgentState::Draft)
    }

    /// A conversation that may sleep to make room: one doing nothing.
    pub fn may_sleep(self) -> bool {
        matches!(self, Self::Agent(AgentState::Idle | AgentState::Failed))
    }
}

/// What a sidebar row shows of a session, the most pressing last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// It finished while its card was not shown.
    Unread,
    Failed,
    Running,
    Waiting,
}

impl Mark {
    /// A chat has one activity mark. Machine availability belongs to the
    /// computer and cannot displace an unread message in its chat list.
    pub(in crate::app) fn from_remote(state: Option<RemoteSessionState>, unread: bool) -> Option<Self> {
        use RemoteSessionState::*;
        match state {
            Some(NeedsApproval | NeedsAnswer) => Some(Self::Waiting),
            Some(Running) => Some(Self::Running),
            Some(Failed) => Some(Self::Failed),
            Some(Unknown | AppNotRunning | Finished | Closed) | None => {
                unread.then_some(Self::Unread)
            }
        }
    }

    /// The mark of a session in `state`, `unread` or not.
    pub fn of(state: Option<State>, unread: bool) -> Option<Self> {
        match state {
            Some(State::Agent(AgentState::Waiting)) => Some(Self::Waiting),
            Some(s) if s.busy() => Some(Self::Running),
            Some(State::Agent(AgentState::Failed)) => Some(Self::Failed),
            _ => unread.then_some(Self::Unread),
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/sessions/state.rs"]
mod unit_tests;
