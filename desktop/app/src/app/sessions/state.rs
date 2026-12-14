//! How a session stands, one state at a time. An Agent conversation and a terminal each
//! have their own states; they never share one set of switches ("running"
//! meant an Agent at work for a conversation but a live process for a terminal, so
//! an idle shell could not close).
use crate::features::agent_bench::{GlobalTab, ItemKind, ItemStatus, RetainedItem};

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
mod unit_tests {
    use super::*;
    use std::path::PathBuf;

    fn tab(
        kind: Option<ItemKind>,
        status: Option<ItemStatus>,
        running: bool,
        waiting: bool,
    ) -> GlobalTab {
        GlobalTab {
            group: None,
            tab: 1,
            root: PathBuf::new(),
            launcher: kind.is_none(),
            kind,
            status,
            active: false,
            running,
            waiting,
            title: String::new(),
            own_title: false,
            icon_key: None,
            retained: None,
        }
    }

    #[test]
    fn an_agent_and_a_terminal_read_their_own_states() {
        use ItemStatus as S;
        let session = Some(ItemKind::Chat);
        let term = Some(ItemKind::Terminal);
        assert_eq!(
            State::of(&tab(None, None, false, false)),
            State::Agent(AgentState::Draft)
        );
        assert_eq!(
            State::of(&tab(session, Some(S::Running), true, false)),
            State::Agent(AgentState::Working)
        );
        assert_eq!(
            State::of(&tab(session, Some(S::Running), true, true)),
            State::Agent(AgentState::Waiting)
        );
        assert_eq!(
            State::of(&tab(session, Some(S::Error), false, false)),
            State::Agent(AgentState::Failed)
        );
        assert_eq!(
            State::of(&tab(session, Some(S::Idle), false, false)),
            State::Agent(AgentState::Idle)
        );
        assert_eq!(
            State::of(&tab(term, None, false, false)),
            State::Terminal(TerminalState::Starting)
        );
        // A live shell at its prompt is idle, not busy: it closes at once.
        let idle = State::of(&tab(term, Some(S::Running), false, false));
        assert_eq!(idle, State::Terminal(TerminalState::Idle));
        assert!(!idle.busy());
        let busy = State::of(&tab(term, Some(S::Running), true, false));
        assert_eq!(busy, State::Terminal(TerminalState::Busy));
        assert!(busy.busy());
        assert_eq!(
            State::of(&tab(term, Some(S::Exited), false, false)),
            State::Terminal(TerminalState::Exited)
        );
    }

    #[test]
    fn marks_put_the_most_pressing_first() {
        let working = Some(State::Agent(AgentState::Working));
        assert_eq!(
            Mark::of(Some(State::Agent(AgentState::Waiting)), true),
            Some(Mark::Waiting)
        );
        assert_eq!(Mark::of(working, true), Some(Mark::Running));
        assert_eq!(
            Mark::of(Some(State::Terminal(TerminalState::Busy)), false),
            Some(Mark::Running)
        );
        assert_eq!(
            Mark::of(Some(State::Agent(AgentState::Failed)), true),
            Some(Mark::Failed)
        );
        assert_eq!(
            Mark::of(Some(State::Agent(AgentState::Idle)), true),
            Some(Mark::Unread)
        );
        assert_eq!(Mark::of(None, false), None);
        assert!(
            Mark::Waiting > Mark::Running
                && Mark::Running > Mark::Failed
                && Mark::Failed > Mark::Unread
        );
    }
}
