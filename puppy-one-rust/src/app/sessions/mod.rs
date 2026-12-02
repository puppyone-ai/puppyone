//! Puppy Two's session store: the one owner of every session (Agent conversation or terminal) the
//! left sidebar lists. It keeps how the user arranged them (machine → Space
//! → card → sessions, saved), which tab runs each session and how each one
//! stands ([`State`]), what finished unseen, and the card shown on the
//! right. The sidebar and the panes only read it and send it commands; the
//! window's global tab container only lays out and runs what it is given.
//!
//! A session binds to the tab running it; a saved conversation without one sleeps
//! and reopens when its card is shown. When a tab goes, the session's kind
//! says what that means: a terminal (a process) or a conversation never sent goes
//! with it, a conversation that ran sleeps. A tab the store did not open joins the
//! card shown (or a card of its own). A new conversation is listed only once its
//! first message goes out (or its Agent starts in a terminal): until then
//! its card is the composer on the main canvas, and there is at most one.
mod arrangement;
mod library;
mod persistence;
mod state;

pub(in crate::app) use library::{
    Archived, CARD_SESSIONS, Card, Library, Machine, Place, Session, Space,
};
pub(in crate::app) use state::{AgentState, Mark, State};

use super::agent_bench::AgentBenchLauncher;
use crate::{
    features::agent_bench::{
        Edge, GlobalTab, Id, ItemKind, RetainedItem, SHELL_MARK, AgentBench, AgentBenchEvent,
    },
    platform::ui_state_store::{self, ResultEvent},
    wake::Wake,
};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc,
};

/// What the store tells the window.
pub(in crate::app) enum SessionsEvent {
    /// A card came to the front; the window's files follow the folder of
    /// the session focused in it.
    Activated { folder: Option<PathBuf> },
}

/// The tab running a session, and how the session stands there.
#[derive(Clone, Debug)]
struct Live {
    tab: Id,
    /// The tab as last seen (`None` until the workbench first reports it).
    seen: Option<GlobalTab>,
    state: State,
}
impl Live {
    fn new(tab: Id, state: State) -> Self {
        Self {
            tab,
            seen: None,
            state,
        }
    }
}

pub(in crate::app) struct Sessions {
    workbench: Entity<AgentBench>,
    launcher: Entity<AgentBenchLauncher>,
    library: Library,
    /// The saved library has been read (nothing is saved before).
    loaded: bool,
    saved: Option<blake3::Hash>,
    wake: Wake,
    store_tx: mpsc::SyncSender<ResultEvent>,
    store_rx: mpsc::Receiver<ResultEvent>,
    /// Session → the tab running it.
    live: HashMap<String, Live>,
    /// Sessions that finished while their card was not shown.
    unread: HashSet<String>,
    /// Sessions by when their card was last shown, the latest last.
    recent: Vec<String>,
    /// The card shown on the right.
    shown: Option<String>,
    /// Each card's focused session, to focus it again.
    focus: HashMap<String, String>,
    /// Dev captures: sessions shown as running, waiting or unread.
    #[cfg(feature = "dev-capture")]
    lab: HashMap<String, Mark>,
}
impl EventEmitter<SessionsEvent> for Sessions {}

impl Sessions {
    pub fn new(
        workbench: Entity<AgentBench>,
        launcher: Entity<AgentBenchLauncher>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, rx) = Wake::channel();
        let (store_tx, store_rx) = mpsc::sync_channel(16);
        cx.spawn_in(window, async move |this, cx| {
            while rx.recv().await.is_ok() {
                if this
                    .update_in(cx, |s, window, cx| s.store_results(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.observe(&workbench, |s, _, cx| s.refresh(cx)).detach();
        cx.observe(&launcher, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&workbench, window, |s, _, event, window, cx| {
            s.workbench_event(event, window, cx)
        })
        .detach();
        // Tests never read or write the user's saved library.
        if cfg!(test) {
            cx.defer_in(window, |s, window, cx| {
                s.loaded = true;
                s.refresh(cx);
                s.ensure_started(window, cx);
            });
        } else {
            ui_state_store::load(store_key(), store_tx.clone(), wake.clone());
        }
        Self {
            workbench,
            launcher,
            library: Library::default(),
            loaded: false,
            saved: None,
            wake,
            store_tx,
            store_rx,
            live: HashMap::new(),
            unread: HashSet::new(),
            recent: Vec::new(),
            shown: None,
            focus: HashMap::new(),
            #[cfg(feature = "dev-capture")]
            lab: HashMap::new(),
        }
    }

    // ------------------------------------------------------------ saved state

    fn store_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Ok(event) = self.store_rx.try_recv() {
            match event {
                ResultEvent::Loaded(_, result) if !self.loaded => {
                    self.loaded = true;
                    match result {
                        Ok(Some(saved)) => {
                            if let Some(mut saved) = persistence::read_library(saved) {
                                // Cards made before the saved ones arrived
                                // stay on top.
                                for card in
                                    std::mem::take(&mut self.library.cards).into_iter().rev()
                                {
                                    saved.insert_first(card);
                                }
                                self.library = saved;
                            }
                        }
                        // The first run brings in the app's earlier conversations.
                        Ok(None) => self.import_earlier_sessions(cx),
                        Err(_) => {}
                    }
                    self.refresh(cx);
                    self.ensure_started(window, cx);
                }
                ResultEvent::Saved(_, Err(error)) => {
                    po_platform::diagnosticln!("Sidebar library not saved: {error}");
                }
                _ => {}
            }
        }
    }

    /// Reads the app's earlier conversations off the main thread; they join
    /// the loose cards below anything made since.
    fn import_earlier_sessions(&mut self, cx: &mut Context<Self>) {
        let path = crate::platform::data_dir().join("agent-runtime/conversations.json");
        let home = crate::platform::paths::home_dir();
        let read = cx.background_executor().spawn(async move {
            let bytes = std::fs::read(path).ok()?;
            persistence::import_conversations_bytes(&bytes, &home)
        });
        cx.spawn(async move |this, cx| {
            let Some(earlier) = read.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                s.library.cards.extend(earlier);
                s.persist();
                cx.notify();
            });
        })
        .detach();
    }

    fn persist(&mut self) {
        if !self.loaded || cfg!(test) {
            return;
        }
        let Some(value) = persistence::to_saved(&self.library) else {
            return;
        };
        let hash = blake3::hash(value.to_string().as_bytes());
        if self.saved != Some(hash)
            && ui_state_store::save(store_key(), value, self.store_tx.clone(), self.wake.clone())
        {
            self.saved = Some(hash);
        }
    }

    /// An empty Agent-view window starts on a new conversation (unless showing a hosted Cloud Project).
    pub(in crate::app) fn ensure_started(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.launcher.read(cx).is_cloud_target() {
            return;
        }
        let workbench = self.workbench.read(cx);
        if workbench.is_global_tabs() && workbench.global_tabs(cx).is_empty() {
            self.new_session(None, window, cx);
        }
    }

    // ------------------------------------------------------------- reading

    /// How the user arranged the sessions.
    pub fn library(&self) -> &Library {
        &self.library
    }

    /// Whether a hosted Cloud Machine is currently open or silently connecting
    /// in this window.
    pub fn hosted_open(&self, cx: &App) -> bool {
        self.launcher.read(cx).is_cloud_target()
    }

    /// The hosted Cloud Machine id currently active (or silently connecting) in
    /// this window, if any.
    pub fn hosted_project(&self, cx: &App) -> Option<String> {
        self.launcher.read(cx).effective_cloud_project()
    }

    /// Switches the Agent bench back from a Cloud Machine (connected or
    /// silently connecting) to this machine's global container when activating
    /// local work.
    fn ensure_local_bench(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.launcher.read(cx).is_cloud_target() {
            self.launcher.update(cx, |l, cx| l.show_local(root, cx));
        }
    }

    /// Hosted Cloud sessions (Team Channels first, then private threads) for
    /// the current Cloud Project.
    pub fn hosted_sessions(&self, cx: &App) -> Vec<crate::workspace::cloud::agent::Session> {
        self.launcher.read(cx).hosted_sessions()
    }

    /// Opens a hosted Cloud session (Team Channel or private thread) in the
    /// main workbench.
    pub fn open_hosted_channel(
        &mut self,
        session: crate::workspace::cloud::agent::Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launcher
            .update(cx, |l, cx| l.open_hosted_session_direct(session, window, cx));
    }

    /// Opens a fresh empty hosted Team Channel tab in the main workbench.
    pub fn new_hosted_team_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.launcher
            .update(cx, |l, cx| l.new_hosted_team_chat(window, cx));
    }

    /// The card shown on the right.
    pub fn shown(&self) -> Option<&str> {
        self.shown.as_deref()
    }

    /// Card `card`'s session focused there last, if it is still the card's.
    pub fn focused<'a>(&self, card: &'a Card) -> Option<&'a Session> {
        let id = self.focus.get(&card.id)?;
        card.sessions.iter().find(|c| c.id == *id)
    }

    /// How session `id` stands: `None` while it sleeps.
    pub fn state(&self, id: &str) -> Option<State> {
        self.live.get(id).map(|l| l.state)
    }

    /// Whether session `session` shows: saved, or its tab has left the
    /// composer (its first message went out, or its Agent started in a
    /// terminal).
    fn started(&self, session: &Session) -> bool {
        !session.is_draft()
            || self
                .live
                .get(&session.id)
                .is_some_and(|l| !l.state.is_draft())
    }

    fn has_started(&self, session: &str) -> bool {
        self.library
            .session(session)
            .is_some_and(|c| self.started(c))
    }

    /// Whether card `card` is listed: one of its sessions has started.
    pub fn listed(&self, card: &Card) -> bool {
        card.sessions.iter().any(|c| self.started(c))
    }

    /// `place`'s listed cards, in order.
    pub fn listed_rows(&self, place: &Place) -> Vec<Card> {
        self.library
            .rows(place)
            .filter(|c| self.listed(c))
            .cloned()
            .collect()
    }

    /// The card of the new conversation not sent yet, wherever it was started.
    fn unsent(&self) -> Option<String> {
        self.library
            .cards
            .iter()
            .find(|c| !self.listed(c) && c.sessions.iter().any(|x| self.live.contains_key(&x.id)))
            .map(|c| c.id.clone())
    }

    /// A session's mark: its Agent's, the shell's for a plain terminal, or
    /// (a new conversation) the Agent its prompt starts on.
    pub fn icon_key(&self, session: &Session, cx: &App) -> Option<String> {
        let seen = self.live.get(&session.id).and_then(|l| l.seen.as_ref());
        if let Some(key) = seen.and_then(|t| t.icon_key.clone()) {
            return Some(key);
        }
        let saved = seen
            .and_then(|t| t.retained.as_ref())
            .or(session.saved.as_ref());
        match saved {
            Some(RetainedItem::Chat { runtime, .. }) => Some(runtime.icon_key().into()),
            Some(RetainedItem::Terminal { runtime, .. }) => {
                Some(runtime.map_or(SHELL_MARK, |r| r.icon_key()).into())
            }
            _ => self.launcher.read(cx).draft_icon_key().map(str::to_owned),
        }
    }

    /// What session `session`'s row shows.
    pub fn mark(&self, session: &str) -> Option<Mark> {
        #[cfg(feature = "dev-capture")]
        if let Some(mark) = self.lab.get(session) {
            return Some(*mark);
        }
        Mark::of(self.state(session), self.unread.contains(session))
    }

    /// A card's most pressing mark.
    pub fn card_mark(&self, card: &Card) -> Option<Mark> {
        card.sessions.iter().filter_map(|c| self.mark(&c.id)).max()
    }

    /// Whether one of card `card`'s sessions is doing something closing
    /// it would cut off.
    pub fn card_busy(&self, card: &Card) -> bool {
        #[cfg(feature = "dev-capture")]
        if card
            .sessions
            .iter()
            .any(|c| self.lab.get(&c.id).is_some_and(|m| *m >= Mark::Running))
        {
            return true;
        }
        card.sessions
            .iter()
            .any(|c| self.state(&c.id).is_some_and(State::busy))
    }

    // ------------------------------------------------------ what the tabs say

    /// The workbench changed: each session follows its tab (folder, title,
    /// what it reopens as, how it stands), a tab nobody opened here joins
    /// the card shown beside its open sessions (else it is a card of its
    /// own), and the card shown is the one whose pane has focus.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let workbench = self.workbench.read(cx);
        if !workbench.is_global_tabs() {
            return;
        }
        let tabs = workbench.global_tabs(cx);
        let home = crate::platform::paths::home_dir();
        let mut changed = false;
        let mut adopted = false;

        let known: HashSet<Id> = self.live.values().map(|l| l.tab).collect();
        for tab in tabs.iter().filter(|t| !known.contains(&t.tab)) {
            let mut session = Session::draft(None);
            follow_tab(&mut session, tab, &home);
            let id = session.id.clone();
            let beside = self.shown.clone().filter(|card| {
                self.library
                    .card(card)
                    .is_some_and(|c| c.sessions.iter().any(|x| self.live.contains_key(&x.id)))
            });
            let joined = tab.group.is_some()
                && beside
                    .is_some_and(|card| self.library.add_session(&card, session.clone(), None));
            if !joined {
                let card = Card::of(Machine::Local, None, session);
                if tab.group.is_some() {
                    self.shown = Some(card.id.clone());
                }
                self.library.insert_first(card);
            }
            self.live.insert(id, Live::new(tab.tab, State::of(tab)));
            adopted |= tab.group.is_some();
            changed = true;
        }

        let listed_before: HashSet<String> = self
            .library
            .cards
            .iter()
            .filter(|c| self.listed(c))
            .map(|c| c.id.clone())
            .collect();
        let by_tab: HashMap<Id, &GlobalTab> = tabs.iter().map(|t| (t.tab, t)).collect();
        let mut focused = None;
        let ids: Vec<String> = self.live.keys().cloned().collect();
        for id in ids {
            let Some(tab) = self.live.get(&id).and_then(|l| by_tab.get(&l.tab)).copied() else {
                continue;
            };
            if let Some(session) = self.library.session_mut(&id) {
                changed |= follow_tab(session, tab, &home);
            }
            if tab.active {
                focused = Some(id.clone());
            }
            let state = State::of(tab);
            let seen = self
                .shown
                .as_ref()
                .is_some_and(|c| self.library.card_of(&id).is_some_and(|card| card.id == *c));
            let live = self.live.get_mut(&id).expect("listed above");
            if live.state.busy() && !state.busy() && !seen {
                self.unread.insert(id.clone());
            }
            live.state = state;
            live.seen = Some(tab.clone());
        }
        // A card whose first session just started joins the list at the top
        // of its place.
        let started: Vec<(String, Place)> = self
            .library
            .cards
            .iter()
            .filter(|c| !listed_before.contains(&c.id) && self.listed(c))
            .map(|c| (c.id.clone(), c.place()))
            .collect();
        for (card, place) in started {
            changed |= self.library.move_to(&card, place, None);
        }
        if let Some(session) = focused
            && let Some(card) = self.library.card_of(&session).map(|c| c.id.clone())
        {
            self.focus.insert(card.clone(), session);
            self.shown = Some(card);
        }
        if adopted {
            self.arrange(cx);
        }
        if changed {
            self.persist();
        }
        cx.notify();
    }

    /// Tab `tab` is gone. A terminal is a process, so it goes with its tab;
    /// so does a conversation never sent. A conversation that ran sleeps and reopens when
    /// its card is shown. The panes left in the card shown share its width
    /// again.
    fn tab_closed(&mut self, tab: Id, cx: &mut Context<Self>) {
        let Some(id) = self.session_of_tab(tab) else {
            return;
        };
        let live = self.live.remove(&id).expect("bound to the tab");
        // An archived session left the library before its tab closed.
        let Some(card) = self.library.card_of(&id).map(|c| c.id.clone()) else {
            return cx.notify();
        };
        let goes =
            live.state.is_terminal() || self.library.session(&id).is_some_and(Session::is_draft);
        if goes {
            self.library.remove_session(&id);
            self.unread.remove(&id);
            self.recent.retain(|r| *r != id);
            if self.focus.get(&card) == Some(&id) {
                self.focus.remove(&card);
            }
            self.persist();
        }
        if self.shown.as_deref() == Some(card.as_str()) {
            if self.library.card(&card).is_some() {
                self.arrange(cx);
            } else {
                self.shown = None;
            }
        }
        cx.notify();
    }

    /// What the panes ask: a pane moved, a card dropped among them, a new
    /// conversation beside one, a pane closed; and the tabs that went.
    fn workbench_event(
        &mut self,
        event: &AgentBenchEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            AgentBenchEvent::GlobalTabClosed(tab) => self.tab_closed(*tab, cx),
            AgentBenchEvent::PaneDropped { tab, target, edge } => {
                let (Some(session), Some(target)) =
                    (self.session_of_tab(*tab), self.session_of_tab(*target))
                else {
                    return;
                };
                let Some(card) = self.library.card_of(&target).map(|c| c.id.clone()) else {
                    return;
                };
                if self
                    .library
                    .move_session(&session, &card, Some((&target, *edge)))
                {
                    self.show_card(&card, Some(session), window, cx);
                }
            }
            AgentBenchEvent::CardDropped {
                card: source,
                target,
                edge,
            } => {
                let Some(target) = self.session_of_tab(*target) else {
                    return;
                };
                let Some(card) = self.library.card_of(&target).map(|c| c.id.clone()) else {
                    return;
                };
                let first = self
                    .library
                    .card(source)
                    .and_then(|c| c.sessions.first())
                    .map(|c| c.id.clone());
                if self.library.merge(source, &card, Some((&target, *edge))) {
                    self.show_card(&card, first, window, cx);
                }
            }
            AgentBenchEvent::GlobalPanesResized => self.keep_sizes(cx),
            AgentBenchEvent::Split { tab, edge } => self.new_beside(*tab, *edge, window, cx),
            AgentBenchEvent::Close(tab) => self.close_pane(*tab, window, cx),
            _ => {}
        }
    }

    fn session_of_tab(&self, tab: Id) -> Option<String> {
        self.live
            .iter()
            .find(|(_, l)| l.tab == tab)
            .map(|(id, _)| id.clone())
    }

    /// The card shown sits on the right as its layout splits it, the
    /// focused session active.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.shown.as_ref().and_then(|c| self.library.card(c)) else {
            return;
        };
        let tree = card
            .layout()
            .to_tree(&|session: &str| self.live.get(session).map(|l| l.tab));
        let active = self
            .focus
            .get(&card.id)
            .and_then(|c| self.live.get(c))
            .map(|l| l.tab);
        self.workbench
            .update(cx, |w, cx| w.show_panes(tree.as_ref(), active, cx));
    }

    /// The user let go of a divider: the card shown keeps its new sizes.
    fn keep_sizes(&mut self, cx: &mut Context<Self>) {
        let Some(tree) = self.workbench.read(cx).shown_panes() else {
            return;
        };
        let Some(card) = self.shown.clone() else {
            return;
        };
        let live = &self.live;
        let tab = |session: &str| live.get(session).map(|l| l.tab);
        let changed = self
            .library
            .card_mut(&card)
            .and_then(|c| c.layout_mut())
            .is_some_and(|layout| layout.take_shares(&tree, &tab));
        if changed {
            self.persist();
        }
    }

    /// The new conversations of card `card` nobody typed in close, and go with
    /// their tabs.
    fn close_untouched(&mut self, card: &str, cx: &mut Context<Self>) {
        let Some(card) = self.library.card(card) else {
            return;
        };
        let untouched: Vec<Id> = card
            .sessions
            .iter()
            .filter(|c| c.is_draft())
            .filter_map(|c| {
                let live = self.live.get(&c.id)?;
                let group = live.seen.as_ref().filter(|t| t.launcher)?.group?;
                self.launcher
                    .read(cx)
                    .is_untouched_blank_launcher(group, live.tab, cx)
                    .then_some(live.tab)
            })
            .collect();
        for tab in untouched {
            self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
        }
    }

    /// Before another conversation opens in `root`: when `root` holds all the conversations
    /// it may, the unseen one shown longest ago that is doing nothing
    /// sleeps. Only conversations sleep (and reopen); a terminal is a
    /// process.
    fn make_room(&mut self, root: &Path, cx: &mut Context<Self>) {
        if self.workbench.read(cx).can_create_for(root, ItemKind::Chat) {
            return;
        }
        let rank = |id: &str| self.recent.iter().position(|r| r == id);
        let sleeper = self
            .live
            .iter()
            .filter(|(_, l)| {
                l.state.may_sleep()
                    && l.seen
                        .as_ref()
                        .is_some_and(|t| t.root.as_path() == root && t.group.is_none())
            })
            .filter(|(id, _)| {
                self.library
                    .session(id)
                    .is_some_and(|c| matches!(c.saved, Some(RetainedItem::Chat { .. })))
            })
            .min_by_key(|(id, _)| rank(id))
            .map(|(_, l)| l.tab);
        if let Some(tab) = sleeper {
            self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
        }
    }

    // ------------------------------------------------------------ commands

    /// Shows card `id` on the right, its sleeping sessions reopened (a
    /// terminal as a new shell in its folder), `focus` (else the session
    /// focused there last) active. The card left behind loses the new conversations
    /// nobody typed in.
    pub fn show_card(
        &mut self,
        id: &str,
        focus: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(left) = self.shown.clone().filter(|c| c != id) {
            self.close_untouched(&left, cx);
        }
        let Some(card) = self.library.card(id).cloned() else {
            return;
        };
        let home = crate::platform::paths::home_dir();
        let entry_root = focus
            .as_ref()
            .and_then(|c| card.sessions.iter().find(|x| &x.id == c))
            .or_else(|| {
                self.focus
                    .get(&card.id)
                    .and_then(|c| card.sessions.iter().find(|x| &x.id == c))
            })
            .or(card.sessions.first())
            .and_then(|c| c.folder.clone())
            .unwrap_or_else(|| home.clone());
        self.ensure_local_bench(entry_root, cx);
        for session in &card.sessions {
            if self.live.contains_key(&session.id) {
                continue;
            }
            let Some(item) = session.saved.clone() else {
                // A new conversation whose tab is gone has nothing to show.
                self.library.remove_session(&session.id);
                continue;
            };
            let root = session.folder.clone().unwrap_or_else(|| home.clone());
            self.make_room(&root, cx);
            self.launcher
                .update(cx, |l, cx| l.allow_root(root.clone(), cx));
            let state = State::reopening(&item);
            if let Some((_, tab)) = self
                .workbench
                .update(cx, |w, cx| w.open_retained(root, item, window, cx))
            {
                self.live.insert(session.id.clone(), Live::new(tab, state));
            }
        }
        let Some(card) = self.library.card(id).cloned() else {
            self.persist();
            return cx.notify();
        };
        if let Some(session) = focus {
            self.focus.insert(card.id.clone(), session);
        }
        self.shown = Some(card.id.clone());
        for session in &card.sessions {
            self.unread.remove(&session.id);
            self.recent.retain(|r| *r != session.id);
            self.recent.push(session.id.clone());
        }
        self.arrange(cx);
        self.workbench
            .update(cx, |w, cx| w.focus_active(window, cx));
        let folder = self
            .focus
            .get(&card.id)
            .and_then(|c| self.library.session(c))
            .or(card.sessions.first())
            .and_then(|c| c.folder.clone());
        cx.emit(SessionsEvent::Activated { folder });
        self.persist();
        cx.notify();
    }

    /// A new conversation, as a card of its own in its place (loose, or in `space`),
    /// working in the home folder until the user picks one. The new conversation not
    /// sent yet is shown instead, with whatever it holds, moved to that
    /// place.
    pub fn new_session(
        &mut self,
        space: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = crate::platform::paths::home_dir();
        self.ensure_local_bench(home.clone(), cx);
        if let Some(card) = self.unsent() {
            if self.library.card(&card).is_some_and(|c| c.space != space) {
                let place = Place {
                    machine: Machine::Local,
                    space: space.clone(),
                };
                self.library.move_to(&card, place, None);
            }
            return self.show_card(&card, None, window, cx);
        }
        self.make_room(&home, cx);
        let session = Session::draft(None);
        let session_id = session.id.clone();
        let card = Card::of(Machine::Local, space, session);
        let card_id = card.id.clone();
        self.library.insert_first(card);
        match self
            .launcher
            .update(cx, |l, cx| l.open_blank_chat(home, window, cx))
        {
            Some((_, tab)) => {
                self.live.insert(
                    session_id.clone(),
                    Live::new(tab, State::Agent(AgentState::Draft)),
                );
                self.show_card(&card_id, Some(session_id), window, cx);
            }
            None => {
                self.library.remove(&card_id);
                cx.notify();
            }
        }
    }

    /// A new conversation on pane `tab`'s `edge`, in its card.
    fn new_beside(&mut self, tab: Id, edge: Edge, window: &mut Window, cx: &mut Context<Self>) {
        let Some((card, after)) = self.session_of_tab(tab).and_then(|session| {
            let card = self.library.card_of(&session)?.id.clone();
            Some((card, session))
        }) else {
            return;
        };
        if self
            .library
            .card(&card)
            .is_some_and(|c| c.sessions.len() >= CARD_SESSIONS)
        {
            return;
        }
        let home = crate::platform::paths::home_dir();
        self.make_room(&home, cx);
        let session = Session::draft(None);
        let session_id = session.id.clone();
        if !self
            .library
            .add_session(&card, session, Some((&after, edge)))
        {
            return;
        }
        match self
            .launcher
            .update(cx, |l, cx| l.open_blank_chat(home, window, cx))
        {
            Some((_, tab)) => {
                self.live.insert(
                    session_id.clone(),
                    Live::new(tab, State::Agent(AgentState::Draft)),
                );
                self.show_card(&card, Some(session_id), window, cx);
            }
            None => {
                self.library.remove_session(&session_id);
                cx.notify();
            }
        }
    }

    /// Pane `tab` closes. A terminal ends (asked about first while a command
    /// runs) and a new conversation never sent goes, both with their tabs. A
    /// conversation stays listed: it leaves a card of several for a card of
    /// its own, or, alone, gives the window back to a new conversation.
    fn close_pane(&mut self, tab: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session_of_tab(tab) else {
            return;
        };
        let Some((card, shared)) = self
            .library
            .card_of(&session)
            .map(|c| (c.id.clone(), c.sessions.len() > 1))
        else {
            return;
        };
        if self
            .live
            .get(&session)
            .is_some_and(|l| l.state.is_terminal())
        {
            self.close_terminal(&session, cx);
        } else if !self.has_started(&session) {
            // The new conversation the window rests on has nowhere to go.
            if shared {
                self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
            }
        } else if !shared {
            self.new_session(None, window, cx);
        } else if self.library.take_out(&session, None).is_some() {
            self.show_card(&card, None, window, cx);
        }
    }

    /// Pane `tab` dropped on card `card` moves into it (last), or, with no
    /// card, leaves for a card of its own in `place`.
    pub fn drop_pane(
        &mut self,
        tab: Id,
        card: Option<&str>,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A new conversation not started stays in the card it was opened in.
        let Some(session) = self.session_of_tab(tab).filter(|c| self.has_started(c)) else {
            return;
        };
        let Some(from) = self.library.card_of(&session).map(|c| c.id.clone()) else {
            return;
        };
        let moved = match card {
            Some(card) if card != from => self.library.move_session(&session, card, None),
            Some(_) => false,
            None => self.library.take_out(&session, Some(place)).is_some(),
        };
        if !moved {
            return;
        }
        // The card it left stays shown without it, unless it went.
        if self.shown.as_deref() == Some(from.as_str()) && self.library.card(&from).is_some() {
            self.show_card(&from, None, window, cx);
        } else if let Some(card) = card {
            self.show_card(card, Some(session), window, cx);
        } else {
            self.persist();
            cx.notify();
        }
    }

    /// Terminal `session` closes: its process ends (asked about first while a
    /// command runs), and it leaves its card with its tab.
    pub fn close_terminal(&mut self, session: &str, cx: &mut Context<Self>) {
        match self.live.get(session).map(|l| l.tab) {
            Some(tab) => self.workbench.update(cx, |w, cx| w.close_tab(tab, cx)),
            None => {
                if self.library.remove_session(session).is_some() {
                    self.persist();
                }
            }
        }
        cx.notify();
    }

    /// Card `id` leaves for the Archived list with its conversations; its
    /// tabs close after it. Nothing archives while it works.
    pub fn archive_card(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(card) = self.library.card(id) else {
            return;
        };
        if self.card_busy(card) {
            return;
        }
        let tabs: Vec<Id> = card
            .sessions
            .iter()
            .filter_map(|c| self.live.get(&c.id).map(|l| l.tab))
            .collect();
        if !self.library.archive_card(id) {
            return;
        }
        for tab in tabs {
            self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
        }
        self.persist();
        cx.notify();
    }

    pub fn archive_space(&mut self, space: &str, cx: &mut Context<Self>) {
        let cards: Vec<Card> = self
            .library
            .cards
            .iter()
            .filter(|c| c.space.as_deref() == Some(space))
            .cloned()
            .collect();
        if cards.iter().any(|c| self.card_busy(c)) {
            return;
        }
        if !self.library.archive_space(space) {
            return;
        }
        for session in cards.iter().flat_map(|c| &c.sessions) {
            if let Some(tab) = self.live.get(&session.id).map(|l| l.tab) {
                self.workbench.update(cx, |w, cx| w.close_tab(tab, cx));
            }
        }
        self.persist();
        cx.notify();
    }

    pub fn restore(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let cards = self.library.restore(index);
        self.persist();
        if let Some(card) = cards.first() {
            self.show_card(card, None, window, cx);
        }
        cx.notify();
    }

    pub fn move_card(
        &mut self,
        id: &str,
        place: Place,
        before: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.library.move_to(id, place, before) {
            self.persist();
            cx.notify();
        }
    }

    /// A new Space named `name` on `machine`, card `with` filed into it.
    pub fn new_space(
        &mut self,
        machine: Machine,
        name: String,
        with: Option<String>,
        cx: &mut Context<Self>,
    ) -> String {
        let space = self.library.add_space(machine.clone(), name);
        if let Some(id) = with {
            self.library.move_to(
                &id,
                Place {
                    machine,
                    space: Some(space.clone()),
                },
                None,
            );
        }
        self.persist();
        cx.notify();
        space
    }

    pub fn rename_space(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        if self.library.rename_space(id, name) {
            self.persist();
        }
        cx.notify();
    }

    pub fn rename_card(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        if self.library.rename_card(id, name) {
            self.persist();
        }
        cx.notify();
    }
}

#[cfg(feature = "dev-capture")]
impl Sessions {
    /// Dev captures (`sidebar-fixture`): two Spaces and loose cards on
    /// several Agents, one card of three sessions side by side, some
    /// running, waiting or finished unseen. The saved sessions sleep;
    /// nothing is saved.
    pub(in crate::app) fn lab_fixture(&mut self, cx: &mut Context<Self>) {
        use crate::agent::connections::legacy_runtime_registry::Runtime;
        self.loaded = false;
        let connect = self
            .library
            .add_space(Machine::Local, "connect-puppyone-project".into());
        let sidebar = self
            .library
            .add_space(Machine::Local, "puppy-two-sidebar".into());
        let lab_session = |title: &str, runtime: Option<Runtime>| {
            let mut session = Session::draft(None);
            session.title = title.into();
            session.saved = Some(match runtime {
                Some(runtime) => RetainedItem::Chat {
                    runtime,
                    thread: Some(format!("lab-{title}")),
                    title: title.into(),
                    runtime_id: Some(runtime.icon_key().into()),
                },
                None => RetainedItem::Terminal {
                    title: title.into(),
                    runtime: None,
                },
            });
            session
        };
        type LabCard<'a> = (
            Option<&'a String>,
            Option<&'a str>,
            Vec<(&'a str, Option<Runtime>, Option<Mark>)>,
        );
        let cards: [LabCard; 8] = [
            (
                None,
                None,
                vec![("Explain error E0502", Some(Runtime::Codex), None)],
            ),
            (
                None,
                None,
                vec![("Rename invoices in Downloads", Some(Runtime::Claude), None)],
            ),
            (
                None,
                None,
                vec![("Weekly report", Some(Runtime::Claude), Some(Mark::Unread))],
            ),
            (Some(&connect), None, vec![("zsh ~", None, None)]),
            (
                Some(&connect),
                None,
                vec![("Connect a PuppyOne project", Some(Runtime::Claude), None)],
            ),
            (
                Some(&sidebar),
                None,
                vec![(
                    "Compare with Rex sessions",
                    Some(Runtime::Codex),
                    Some(Mark::Unread),
                )],
            ),
            (
                Some(&sidebar),
                Some("Sidebar team"),
                vec![
                    (
                        "Sidebar rewrite",
                        Some(Runtime::Claude),
                        Some(Mark::Running),
                    ),
                    (
                        "Drag rows between Spaces",
                        Some(Runtime::Codex),
                        Some(Mark::Waiting),
                    ),
                    ("zsh ~/project/puppy-two", None, None),
                ],
            ),
            (
                Some(&sidebar),
                None,
                vec![("Spaces data model", Some(Runtime::Pi), None)],
            ),
        ];
        for (space, name, sessions) in cards {
            let mut sessions = sessions.into_iter().map(|(title, runtime, mark)| {
                let session = lab_session(title, runtime);
                if let Some(mark) = mark {
                    self.lab.insert(session.id.clone(), mark);
                }
                session
            });
            let mut card = Card::of(Machine::Local, space.cloned(), sessions.next().unwrap());
            for session in sessions {
                card.put(session, None);
            }
            card.name = name.map(str::to_owned);
            self.library.insert_first(card);
        }
        cx.notify();
    }
}

#[cfg(test)]
impl Sessions {
    /// Cards in the order they show: their Space's name (none when loose)
    /// and their sessions' titles ("" for a new conversation).
    pub(in crate::app) fn cards_for_test(&self) -> Vec<(Option<String>, Vec<String>)> {
        let mut out = Vec::new();
        let named = |c: &Card| {
            let space = c
                .space
                .as_ref()
                .and_then(|s| self.library.space(s))
                .map(|s| s.name.clone());
            (space, c.sessions.iter().map(|x| x.title.clone()).collect())
        };
        for space in self.library.spaces_of(&Machine::Local) {
            let place = Place {
                machine: Machine::Local,
                space: Some(space.id.clone()),
            };
            out.extend(self.library.rows(&place).map(named));
        }
        out.extend(self.library.rows(&Place::loose(Machine::Local)).map(named));
        out
    }
    /// Listed cards in the order they show: their Space's name (none when
    /// loose), their title, and whether they hold only new conversations.
    pub(in crate::app) fn rows_for_test(&self) -> Vec<(Option<String>, String, bool)> {
        let named = |c: &Card| {
            let space = c
                .space
                .as_ref()
                .and_then(|s| self.library.space(s))
                .map(|s| s.name.clone());
            (
                space,
                c.title().unwrap_or_default().to_owned(),
                c.is_draft(),
            )
        };
        let mut out = Vec::new();
        for space in self.library.spaces_of(&Machine::Local) {
            let place = Place {
                machine: Machine::Local,
                space: Some(space.id.clone()),
            };
            out.extend(self.listed_rows(&place).iter().map(named));
        }
        out.extend(
            self.listed_rows(&Place::loose(Machine::Local))
                .iter()
                .map(named),
        );
        out
    }
    /// New conversations not sent yet (none of them listed).
    pub(in crate::app) fn unsent_for_test(&self) -> usize {
        self.library
            .cards
            .iter()
            .filter(|c| !self.listed(c))
            .map(|c| c.sessions.len())
            .sum()
    }
    pub(in crate::app) fn add_space_for_test(&mut self, name: &str) -> String {
        self.library.add_space(Machine::Local, name.into())
    }
    /// A card of one saved session that sleeps (no tab), first among the
    /// loose cards. Returns the card.
    pub(in crate::app) fn add_saved_session_for_test(
        &mut self,
        title: &str,
        folder: Option<PathBuf>,
    ) -> String {
        let mut session = Session::draft(folder);
        session.title = title.into();
        session.saved = Some(RetainedItem::Chat {
            runtime: crate::agent::connections::legacy_runtime_registry::Runtime::Codex,
            thread: Some(format!("thread-{title}")),
            title: title.into(),
            runtime_id: Some("codex".into()),
        });
        let card = Card::of(Machine::Local, None, session);
        let id = card.id.clone();
        self.library.insert_first(card);
        id
    }
    pub(in crate::app) fn card_for_test(&self, title: &str) -> Option<String> {
        self.library
            .cards
            .iter()
            .find(|c| c.title() == Some(title))
            .map(|c| c.id.clone())
    }
    pub(in crate::app) fn shown_for_test(&self) -> Option<String> {
        self.shown.clone()
    }
    pub(in crate::app) fn show_for_test(
        &mut self,
        card: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_card(card, None, window, cx);
    }
    pub(in crate::app) fn move_for_test(
        &mut self,
        card: &str,
        space: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let place = Place {
            machine: Machine::Local,
            space,
        };
        self.move_card(card, place, None, cx);
    }
    pub(in crate::app) fn archive_for_test(&mut self, card: &str, cx: &mut Context<Self>) {
        self.archive_card(card, cx);
    }
    pub(in crate::app) fn archive_space_for_test(&mut self, space: &str, cx: &mut Context<Self>) {
        self.archive_space(space, cx);
    }
    pub(in crate::app) fn restore_for_test(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.restore(index, window, cx);
    }
    pub(in crate::app) fn archived_len_for_test(&self) -> usize {
        self.library.archived.len()
    }
    /// Whether every session of card `card` runs in a tab.
    pub(in crate::app) fn is_open_for_test(&self, card: &str) -> bool {
        self.library
            .card(card)
            .is_some_and(|c| c.sessions.iter().all(|x| self.live.contains_key(&x.id)))
    }
    /// The tab running each session of card `card`, left to right.
    pub(in crate::app) fn tabs_for_test(&self, card: &str) -> Vec<Id> {
        self.library
            .card(card)
            .map(|c| {
                c.sessions
                    .iter()
                    .filter_map(|x| self.live.get(&x.id).map(|l| l.tab))
                    .collect()
            })
            .unwrap_or_default()
    }
    /// How the sessions of card `card` stand, left to right (`None` asleep).
    pub(in crate::app) fn states_for_test(&self, card: &str) -> Vec<Option<State>> {
        self.library
            .card(card)
            .map(|c| c.sessions.iter().map(|x| self.state(&x.id)).collect())
            .unwrap_or_default()
    }
}

/// The session follows its tab: the folder it works in, its title and what
/// it reopens as. Returns whether the session changed.
fn follow_tab(session: &mut Session, tab: &GlobalTab, home: &Path) -> bool {
    let mut changed = false;
    let folder = (tab.root != home).then(|| tab.root.clone());
    if session.folder != folder {
        session.folder = folder;
        changed = true;
    }
    if tab.own_title && !tab.title.trim().is_empty() && session.title != tab.title {
        session.title = tab.title.clone();
        changed = true;
    }
    let saved = tab.retained.as_ref().filter(|item| match item {
        RetainedItem::Chat { thread, .. } => thread.is_some(),
        RetainedItem::Terminal { .. } => true,
        RetainedItem::Launcher => false,
    });
    if let Some(item) = saved
        && session.saved.as_ref() != Some(item)
    {
        session.saved = Some(item.clone());
        changed = true;
    }
    changed
}

fn store_key() -> PathBuf {
    PathBuf::from(library::STORE_KEY)
}
