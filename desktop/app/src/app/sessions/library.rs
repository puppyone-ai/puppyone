//! How the user arranged their sessions, as the session store saves it:
//! each computer's session groups and loose cards, in the order the user left them.
//! A card is a workspace: the sessions (Agent
//! conversations and terminals) it shows side by side, left to right. A session's folder is one of its own
//! facts; it never decides where the session sits.
//!
//! Boundary note (desktop-only): machine ownership classification
//! (`ConnectionTarget::{from_session_target, classify, classify_session}`) and
//! computer-identity / appearance resolution (`workspace::computer_identity`)
//! live in `po-workspace`. The remainder of this file stays in `desktop/app`
//! because `Card`, `SessionGroup`, `Place`, `CardPlacement`, multi-pane `Arrangement`
//! splits (`Edge`), `RetainedItem`, and sidebar drag/drop reconciliation are
//! desktop ADE workbench layout persistence concepts not used by mobile.
use super::arrangement::Arrangement;
use crate::features::agent_bench::{Edge, MAX_PANES, RetainedItem};
use crate::workspace::cloud::catalog::CloudEntry;
use crate::workspace::computer_identity::{self, ComputerIdentity};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
};

/// The saved state's key in the UI state store.
pub(super) const STORE_KEY: &str = "__puppytwo_sidebar_library__";
pub(super) const VERSION: u8 = 3;
/// Bound removed conversation IDs per source so refreshes respect sidebar removals.
const DISMISSED_LIMIT: usize = 500;
/// Existing persisted marker for a row discovered only through the status feed.
/// Opening and saving a real conversation replaces it with its provider.
const STATUS_ONLY_RUNTIME: &str = "remote-host";
/// Sessions one card shows side by side: as many as its panes.
pub const CARD_SESSIONS: usize = MAX_PANES;

/// The computer a session runs on (`This Mac`, `Personal Machine`,
/// `<Team> Machine`, or `Other Machine`), shared directly with IDE View.
pub type Machine = crate::workspace::machine::ConnectionTarget;

/// A group of cards on one computer. Keep the saved `spaces` and `space` keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub machine: Machine,
    /// The user folded it: the sidebar shows its heading only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
}

/// One session of a card: an Agent conversation or a terminal, or a new
/// conversation not yet sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    /// The local folder it works in; `None` runs it in the home folder.
    #[serde(default)]
    pub folder: Option<PathBuf>,
    /// The Cloud project ID it works in when hosted on a Cloud Machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_project: Option<String>,
    /// Another physical computer's device ID when backed by Channel 1 (`RemoteHost`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_device: Option<String>,
    /// Shared folder ID on `remote_device` for this remote session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_folder: Option<String>,
    /// Whether this hosted Cloud task is visible to the team (`visibility == "project"`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// Cloud user id that currently owns this hosted task (`None` for local/legacy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<String>,
    /// Display name of the current hosted task owner, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    #[serde(default)]
    pub title: String,
    /// A legacy sidebar rename waiting for its first successful Host write.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) import_name: bool,
    /// Last activity timestamp (Unix epoch milliseconds), populated from Cloud
    /// session metadata, imported history, and live local turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at_ms: Option<i64>,
    /// Explicit user sends on this client only. Status, restore and title updates never advance it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_order: Option<u64>,
    /// What it reopens as, once it has run. A new conversation has none and is
    /// never saved.
    #[serde(default)]
    pub saved: Option<RetainedItem>,
}
impl Session {
    pub fn draft(folder: Option<PathBuf>) -> Self {
        Self {
            id: new_id(),
            folder,
            sent_order: None,
            cloud_project: None,
            remote_device: None,
            remote_folder: None,
            shared: false,
            owner_user_id: None,
            owner_name: None,
            title: String::new(),
            import_name: false,
            updated_at_ms: None,
            saved: None,
        }
    }
    pub fn cloud_draft(project_id: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            folder: None,
            sent_order: None,
            cloud_project: Some(project_id.into()),
            remote_device: None,
            remote_folder: None,
            shared: false,
            owner_user_id: None,
            owner_name: None,
            title: String::new(),
            import_name: false,
            updated_at_ms: None,
            saved: None,
        }
    }
    pub fn remote_draft(device_id: impl Into<String>, folder_id: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            folder: None,
            cloud_project: None,
            sent_order: None,
            remote_device: Some(device_id.into()),
            remote_folder: Some(folder_id.into()),
            shared: false,
            owner_user_id: None,
            owner_name: None,
            title: String::new(),
            import_name: false,
            updated_at_ms: None,
            saved: None,
        }
    }
    pub fn machine(&self) -> Machine {
        Machine::from_session_target(self.cloud_project.as_deref(), self.remote_device.as_deref())
    }
    pub fn thread_id(&self) -> Option<&str> {
        match &self.saved {
            Some(RetainedItem::Chat { thread, .. }) => thread.as_deref(),
            _ => None,
        }
    }
    pub(super) fn chat_title(&self) -> Option<&str> {
        if !matches!(self.saved, Some(RetainedItem::Chat { .. })) {
            return None;
        }
        crate::agent::contract::display_state::sanitize_session_title(&self.title)
    }

    /// Layout cache of the Host record. Never save a second copy on the tab.
    pub(super) fn set_record_title(&mut self, title: &str) -> bool {
        if self.title == title || self.import_name {
            return false;
        }
        title.clone_into(&mut self.title);
        true
    }

    fn status_only(&self) -> bool {
        matches!(
            &self.saved,
            Some(RetainedItem::Chat { runtime_id: Some(id), .. }) if id == STATUS_ONLY_RUNTIME
        )
    }
    /// A restoring tab can already report a thread ID but no provider.
    /// Preserve both a known provider and the status-only marker that lets
    /// the directory fill this same row when its reply arrives first.
    pub(super) fn awaiting_remote_identity(&self, item: &RetainedItem) -> bool {
        self.remote_device.is_some()
            && matches!(item, RetainedItem::Chat { thread: Some(id), runtime, runtime_id, .. }
                if self.thread_id() == Some(id.as_str()) && runtime.is_empty() && runtime_id.is_none())
    }
    pub fn is_draft(&self) -> bool {
        self.saved.is_none()
    }
    /// A terminal: a process, closed with its tab.
    pub fn is_terminal(&self) -> bool {
        matches!(self.saved, Some(RetainedItem::Terminal { .. }))
    }
}

pub(super) fn chat_record_title<'a>(raw: &'a str, provider: &str) -> Option<&'a str> {
    use crate::agent::contract::{display_state, provider_catalog};
    let title = display_state::sanitize_session_title(raw)?;
    if title.ends_with(" session") {
        let label = provider_catalog::canonical_display_name(provider);
        if display_state::is_placeholder_session_title(title, label.as_deref().unwrap_or(provider))
        {
            return None;
        }
    }
    Some(title)
}

/// One row: a workspace showing its sessions split as the user arranged them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    #[serde(default)]
    pub machine: Machine,
    #[serde(default)]
    pub space: Option<String>,
    /// Only split workspaces and non-chat cards have layout names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// In reading order (left to right, top to bottom) as `layout` places
    /// them. Changed only through the card, which keeps both in step. Saved
    /// as `chats`, the key cards have always had.
    #[serde(default, rename = "chats")]
    pub sessions: Vec<Session>,
    /// How the sessions share the card; a card saved before cards kept one
    /// reads as equal columns.
    #[serde(default)]
    layout: Option<Arrangement>,
}
impl Card {
    pub fn of(machine: Machine, space: Option<String>, session: Session) -> Self {
        Self {
            id: new_card_id(),
            machine,
            space,
            name: None,
            layout: Some(Arrangement::pane(&session.id)),
            sessions: vec![session],
        }
    }
    /// How the sessions share the card.
    pub fn layout(&self) -> Arrangement {
        self.layout
            .clone()
            .filter(|l| self.matches(l))
            .or_else(|| Arrangement::columns(self.sessions.iter().map(|c| c.id.as_str())))
            .unwrap_or_else(|| Arrangement::pane(""))
    }
    pub fn layout_mut(&mut self) -> Option<&mut Arrangement> {
        self.mend();
        self.layout.as_mut()
    }
    /// Whether `layout` places exactly this card's sessions.
    fn matches(&self, layout: &Arrangement) -> bool {
        let mut placed = layout.sessions();
        placed.sort_unstable();
        let mut sessions: Vec<&str> = self.sessions.iter().map(|c| c.id.as_str()).collect();
        sessions.sort_unstable();
        placed == sessions
    }
    /// A layout that is missing or places other sessions than the card's
    /// becomes equal columns; the sessions follow the layout's order.
    fn mend(&mut self) {
        if !self.layout.as_ref().is_some_and(|l| self.matches(l)) {
            self.layout = Arrangement::columns(self.sessions.iter().map(|c| c.id.as_str()));
        }
        if let Some(layout) = &self.layout {
            let order = layout.sessions();
            self.sessions
                .sort_by_key(|c| order.iter().position(|s| *s == c.id).unwrap_or(usize::MAX));
        }
    }
    /// Session `session` joins the card on `at`'s edge of a session (halving its
    /// room), or as a last column.
    pub fn put(&mut self, session: Session, at: Option<(&str, Edge)>) {
        self.mend();
        let pane = Arrangement::pane(&session.id);
        self.layout = Some(match (self.layout.take(), at) {
            (Some(layout), Some((target, edge))) if layout.contains(target) => {
                layout.insert_at(target, edge, pane)
            }
            (Some(layout), _) => layout.append(pane),
            (None, _) => pane,
        });
        self.sessions.push(session);
        self.mend();
    }
    /// Card `other`'s sessions join this one, split as they were, on `at`'s
    /// edge of a session or as a last column.
    fn take_in(&mut self, mut other: Card, at: Option<(&str, Edge)>) {
        self.mend();
        other.mend();
        let joining = other.layout.take();
        self.layout = match (self.layout.take(), joining) {
            (Some(layout), Some(joining)) => Some(match at {
                Some((target, edge)) if layout.contains(target) => {
                    layout.insert_at(target, edge, joining)
                }
                _ => layout.append(joining),
            }),
            (layout, joining) => layout.or(joining),
        };
        self.sessions.extend(other.sessions);
        self.mend();
    }
    /// Session `id` leaves the card; its room goes to its neighbours.
    pub fn take(&mut self, id: &str) -> Option<Session> {
        let at = self.sessions.iter().position(|c| c.id == id)?;
        let session = self.sessions.remove(at);
        if self.single_chat().is_some() {
            self.name = None;
        }
        self.layout = self.layout.take().and_then(|l| l.without(id));
        self.mend();
        Some(session)
    }
    /// Only the sessions `keep` keeps stay.
    pub(super) fn retain(&mut self, keep: impl Fn(&Session) -> bool) {
        let gone: Vec<String> = self
            .sessions
            .iter()
            .filter(|c| !keep(c))
            .map(|c| c.id.clone())
            .collect();
        for id in gone {
            self.take(&id);
        }
    }
    pub(super) fn single_chat(&self) -> Option<&Session> {
        match self.sessions.as_slice() {
            [s] if matches!(s.saved, Some(RetainedItem::Chat { .. })) => Some(s),
            _ => None,
        }
    }

    /// Its name, or its first named session's; `None` for new conversations only.
    pub fn title(&self) -> Option<&str> {
        if let Some(chat) = self.single_chat() {
            return chat.chat_title();
        }
        self.name.as_deref().or_else(|| {
            self.sessions
                .iter()
                .map(|c| c.title.trim())
                .find(|t| !t.is_empty())
        })
    }
    /// Only a bare status row is a placeholder. Never mask a named card,
    /// a split workspace, or a Host-confirmed chat with no display metadata.
    pub(super) fn is_remote_placeholder(&self) -> bool {
        self.machine.is_remote()
            && matches!(self.sessions.as_slice(), [session] if session.status_only())
            && self
                .title()
                .and_then(crate::agent::contract::display_state::sanitize_session_title)
                .is_none()
    }
    pub fn is_draft(&self) -> bool {
        self.sessions.iter().all(Session::is_draft)
    }
    /// Latest recorded activity timestamp (Unix ms) across this card's sessions.
    pub fn updated_at_ms(&self) -> Option<i64> {
        self.sessions.iter().filter_map(|s| s.updated_at_ms).max()
    }
    pub fn place(&self) -> Place {
        Place {
            machine: self.machine.clone(),
            space: self.space.clone(),
        }
    }
}

/// A server-side Cloud session removed from the sidebar, remembered silently so
/// subsequent server polls do not zombie-reinsert it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DismissedCloudSession {
    pub project_id: String,
    pub thread_id: String,
}

/// Where an extracted or repositioned card lands inside a sidebar [`Place`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardPlacement {
    /// First card in `place`.
    First,
    /// Last card in `place`.
    Last,
    /// Immediately after the card the session left when staying in the same
    /// place, otherwise first in `place`.
    AfterSource,
    /// Immediately before card `id` in `place`.
    Before(String),
    /// Immediately after card `id` in `place`.
    After(String),
}

/// Where a card sits: a machine's loose cards, or one of its Spaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub machine: Machine,
    pub space: Option<String>,
}
impl Place {
    pub fn loose(machine: Machine) -> Self {
        Self {
            machine,
            space: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub(super) version: u8,
    #[serde(default)]
    pub spaces: Vec<SessionGroup>,
    /// Every place's cards, each place in its own order.
    #[serde(default)]
    pub cards: Vec<Card>,
    /// Removed cloud conversations suppressed from future server reconciliation.
    #[serde(default)]
    pub dismissed_cloud: Vec<DismissedCloudSession>,
    /// Explicit removals only, keyed by (device, thread) like the status feed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) dismissed_remote: Vec<(String, String)>,
    /// Custom computer names, shapes, and colors keyed by `"local"` or Cloud project id.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub computer_identities: HashMap<String, ComputerIdentity>,
    /// Cloud Machines whose look (shape, color, banner) was chosen here and is
    /// not yet confirmed saved in the cloud. Kept across launches until the
    /// cloud accepts it, so a failed save is retried instead of lost, and the
    /// cloud's older copy never overwrites it meanwhile.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    unsynced_appearances: BTreeSet<String>,
    /// Looks for the listed Cloud Machines nobody customised, chosen from the
    /// whole list so two machines never share a color (derived; not saved).
    #[serde(skip)]
    default_identities: DefaultIdentities,
}

/// [`Library::default_identities`]: recomputed from the Cloud list on every
/// sync, so it takes no part in comparing two saved libraries.
#[derive(Clone, Debug, Default)]
struct DefaultIdentities(HashMap<String, ComputerIdentity>);
impl PartialEq for DefaultIdentities {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// `preferred` when no one uses it yet, else the next unused entry of
/// `palette` after it; once every entry is used a new round starts.
impl Library {
    /// Sections use a local ordinal rather than the computer clock or imported
    /// activity timestamps. Rows keep the library's one real order: sending
    /// promotes within the same Place, and an explicit drag still works afterwards.
    pub(super) fn record_send(&mut self, id: &str) -> bool {
        let Some(index) = self.cards.iter().position(|card| {
            card.machine.is_local() && card.sessions.iter().any(|session| session.id == id)
        }) else {
            return false;
        };
        let last = self
            .cards
            .iter()
            .flat_map(|card| &card.sessions)
            .filter_map(|s| s.sent_order)
            .max()
            .unwrap_or(0);
        let mut card = self.cards.remove(index);
        if let Some(session) = card.sessions.iter_mut().find(|s| s.id == id) {
            session.sent_order = Some(last.saturating_add(1));
        }
        if let Some(space) = &card.space {
            self.fold_session_group(space, false);
        }
        self.insert_first(card);
        true
    }

    /// Upgrade legacy addresses only from the signed-in catalog. Keep the
    /// original folder, thread, card, order and draft, including offline ones.
    /// An absent or revoked registration has no mapping.
    pub(super) fn upgrade_remote_address(&mut self, registration: &str, device: &str) -> bool {
        if registration.eq_ignore_ascii_case(device) {
            return false;
        }
        let mut changed = false;
        let mut upgrade = |id: &mut String| {
            if id.eq_ignore_ascii_case(registration) {
                *id = device.to_owned();
                changed = true;
            }
        };
        for space in &mut self.spaces {
            if let Machine::Remote(id) = &mut space.machine {
                upgrade(id);
            }
        }
        for card in &mut self.cards {
            if let Machine::Remote(id) = &mut card.machine {
                upgrade(id);
            }
            for session in &mut card.sessions {
                if let Some(id) = &mut session.remote_device {
                    upgrade(id);
                }
            }
        }
        for (id, _) in &mut self.dismissed_remote {
            upgrade(id);
        }
        changed
    }

    pub fn set_computer_identity(&mut self, key: String, identity: ComputerIdentity) {
        self.computer_identities
            .insert(key, computer_identity::normalize_identity(identity));
    }

    /// Hydrates cloud-persisted visual identities (`projects.appearance`) from
    /// `CloudCatalog` into local `computer_identities` cache. Cloud is the
    /// single source of truth whenever `entry.appearance` is present, except
    /// for a look chosen here that the cloud has not accepted yet; existing
    /// local display aliases (`name`) are preserved.
    ///
    /// A machine the user may manage that has a look here but none in the
    /// cloud (chosen while saving failed, or before the cloud kept looks) is
    /// queued to be saved. Uncustomised machines get collision-free defaults.
    pub fn sync_cloud_appearances(&mut self, entries: &[CloudEntry]) -> bool {
        computer_identity::sync_cloud_appearances(
            &mut self.computer_identities,
            &mut self.unsynced_appearances,
            &mut self.default_identities.0,
            entries,
        )
    }

    /// Cloud Machines whose look still waits to be saved, in a stable order.
    pub fn unsynced_appearances(&self) -> impl Iterator<Item = &str> {
        self.unsynced_appearances.iter().map(String::as_str)
    }

    /// Queues `project_id`'s look to be saved in the cloud.
    pub fn mark_appearance_unsynced(&mut self, project_id: &str) -> bool {
        project_id != "local" && self.unsynced_appearances.insert(project_id.to_owned())
    }

    /// The cloud has `project_id`'s look (or will never take it).
    pub fn mark_appearance_synced(&mut self, project_id: &str) -> bool {
        self.unsynced_appearances.remove(project_id)
    }

    /// Resolves the identity for `"local"` and every visible Cloud Computer id.
    ///
    /// Priority for each Cloud Computer:
    /// 1. Persisted / cloud-synced identity in `computer_identities`.
    /// 2. The collision-free default chosen from the whole Cloud list.
    /// 3. Deterministic order-independent hash fallback (`cloud_deterministic(id)`)
    ///    for a machine not in the list yet.
    pub fn resolve_computer_identities(
        &self,
        cloud_ids: &[&str],
    ) -> HashMap<String, ComputerIdentity> {
        computer_identity::resolve_identities(
            &self.computer_identities,
            &self.default_identities.0,
            cloud_ids,
        )
    }

    /// Looks every listed Cloud Machine wears right now (its own or its
    /// default), for picking fresh ones for a new machine.
    pub fn cloud_identities_in_use(&self) -> impl Iterator<Item = &ComputerIdentity> {
        self.computer_identities
            .iter()
            .filter(|(key, _)| key.as_str() != "local")
            .map(|(_, identity)| identity)
            .chain(self.default_identities.0.values())
    }

    /// Cards whose SessionGroup is gone fall back to their machine's loose cards.
    pub(super) fn normalized(mut self) -> Self {
        let spaces: Vec<String> = self.spaces.iter().map(|s| s.id.clone()).collect();
        for card in &mut self.cards {
            if card.space.as_ref().is_some_and(|s| !spaces.contains(s)) {
                card.space = None;
            }
            card.mend();
        }
        self.cards.retain(|c| !c.sessions.is_empty());
        self
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id)
    }
    pub fn card_mut(&mut self, id: &str) -> Option<&mut Card> {
        self.cards.iter_mut().find(|c| c.id == id)
    }
    /// The card showing session `id`.
    pub fn card_of(&self, session: &str) -> Option<&Card> {
        self.cards
            .iter()
            .find(|c| c.sessions.iter().any(|x| x.id == session))
    }
    pub fn session(&self, id: &str) -> Option<&Session> {
        self.cards
            .iter()
            .flat_map(|c| &c.sessions)
            .find(|c| c.id == id)
    }
    pub fn session_mut(&mut self, id: &str) -> Option<&mut Session> {
        self.cards
            .iter_mut()
            .flat_map(|c| &mut c.sessions)
            .find(|c| c.id == id)
    }
    pub fn space(&self, id: &str) -> Option<&SessionGroup> {
        self.spaces.iter().find(|s| s.id == id)
    }
    /// A place's cards, in order.
    pub fn rows<'a>(&'a self, place: &'a Place) -> impl Iterator<Item = &'a Card> + 'a {
        self.cards.iter().filter(move |c| c.place() == *place)
    }
    /// A computer's session groups, in order.
    pub fn session_groups_of<'a>(
        &'a self,
        machine: &'a Machine,
    ) -> impl Iterator<Item = &'a SessionGroup> + 'a {
        self.spaces.iter().filter(move |s| &s.machine == machine)
    }

    /// `card` becomes the first of its place.
    pub fn insert_first(&mut self, card: Card) {
        let place = card.place();
        let at = self
            .cards
            .iter()
            .position(|c| c.place() == place)
            .unwrap_or(self.cards.len());
        self.cards.insert(at, card);
    }
    /// `card` becomes the last of its place.
    pub fn insert_last(&mut self, card: Card) {
        let place = card.place();
        let at = self
            .cards
            .iter()
            .rposition(|c| c.place() == place)
            .map_or(self.cards.len(), |i| i + 1);
        self.cards.insert(at, card);
    }
    fn insert_at_placement(
        &mut self,
        card: Card,
        placement: &CardPlacement,
        source_id: Option<&str>,
        same_place_as_source: bool,
    ) {
        let place = card.place();
        match placement {
            CardPlacement::First => self.insert_first(card),
            CardPlacement::Last => self.insert_last(card),
            CardPlacement::AfterSource => {
                match source_id.and_then(|sid| self.cards.iter().position(|c| c.id == sid)) {
                    Some(at) if same_place_as_source => self.cards.insert(at + 1, card),
                    _ => self.insert_first(card),
                }
            }
            CardPlacement::Before(anchor) => {
                match self.cards.iter().position(|c| c.id == *anchor) {
                    Some(at) if self.cards[at].place() == place => self.cards.insert(at, card),
                    _ => self.insert_first(card),
                }
            }
            CardPlacement::After(anchor) => match self.cards.iter().position(|c| c.id == *anchor) {
                Some(at) if self.cards[at].place() == place => self.cards.insert(at + 1, card),
                _ => self.insert_last(card),
            },
        }
    }
    pub fn remove(&mut self, id: &str) -> Option<Card> {
        let at = self.cards.iter().position(|c| c.id == id)?;
        Some(self.cards.remove(at))
    }
    /// Moves card `id` into `place` (on its own machine), before the card
    /// `before`, or first when `before` is `None`.
    pub fn move_to(&mut self, id: &str, place: Place, before: Option<&str>) -> bool {
        let placement = match before {
            Some(b) => CardPlacement::Before(b.to_owned()),
            None => CardPlacement::First,
        };
        self.move_to_placement(id, place, placement)
    }

    /// Moves card `id` into `place` (on its own machine) at `placement`
    /// (`First`, `Last`, `Before(anchor)`, or `After(anchor)`). Returns `false`
    /// when rejected (cross-machine / invalid SessionGroup) or when order and place
    /// did not change.
    pub fn move_to_placement(&mut self, id: &str, place: Place, placement: CardPlacement) -> bool {
        if matches!(
            &placement,
            CardPlacement::Before(anchor) | CardPlacement::After(anchor) if anchor == id
        ) {
            return false;
        }
        let Some(card) = self.card(id) else {
            return false;
        };
        let home = card.place();
        if card.machine != place.machine
            || place.space.as_ref().is_some_and(|s| {
                self.space(s)
                    .is_none_or(|space| space.machine != place.machine)
            })
        {
            return false;
        }
        let before_order: Vec<String> = self.rows(&place).map(|c| c.id.clone()).collect();
        let Some(mut card) = self.remove(id) else {
            return false;
        };
        card.space = place.space.clone();
        self.insert_at_placement(card, &placement, None, false);
        let after_order: Vec<String> = self.rows(&place).map(|c| c.id.clone()).collect();
        !(place == home && before_order == after_order)
    }
    /// Moves a draft or newly started card onto `machine` (and optional `space`
    /// belonging to `machine`), placing it first there. Used when a blank chat
    /// switches its target Machine in place via the Place picker.
    pub fn rehome_card(&mut self, id: &str, machine: Machine, space: Option<String>) -> bool {
        let valid_space = space.filter(|s| {
            self.space(s)
                .is_some_and(|existing| existing.machine == machine)
        });
        let Some(mut card) = self.remove(id) else {
            return false;
        };
        card.machine = machine;
        card.space = valid_space;
        self.insert_first(card);
        true
    }
    /// Reconciles server-side Cloud Machine conversations (Team Channels and
    /// private chats) into `Library` under `Machine::Cloud(project_id)`.
    ///
    /// - Sessions already tracked in any active Card (loose, inside a SessionGroup, or
    ///   inside a multi-pane split Card) keep their user-chosen position and
    ///   only refresh their `shared` flag and title.
    /// - Sessions the user removed stay dismissed.
    /// - New server sessions join as sleeping loose Cards under that Cloud Machine.
    #[allow(dead_code)]
    pub fn reconcile_cloud_sessions(
        &mut self,
        project_id: &str,
        sessions: &[crate::workspace::cloud::agent::Session],
    ) -> bool {
        use crate::agent::contract::runtime::Runtime;
        let machine = Machine::cloud(project_id);
        let mut changed = false;
        for remote in sessions {
            let remote_title = remote
                .title
                .as_deref()
                .and_then(crate::agent::contract::display_state::sanitize_session_title)
                .map(str::to_owned);
            let is_shared = remote.is_shared();
            let remote_updated = (!remote.updated_at.is_empty())
                .then(|| crate::clock::date_parse(&remote.updated_at))
                .flatten();
            // 1. Update any existing active session in place without disturbing its Card/SessionGroup.
            if let Some(existing) = self
                .cards
                .iter_mut()
                .flat_map(|c| &mut c.sessions)
                .find(|s| {
                    s.cloud_project.as_deref() == Some(project_id)
                        && s.thread_id() == Some(remote.id.as_str())
                })
            {
                if existing.shared != is_shared {
                    existing.shared = is_shared;
                    changed = true;
                }
                if remote.owner_user_id.is_some() && existing.owner_user_id != remote.owner_user_id
                {
                    existing.owner_user_id = remote.owner_user_id.clone();
                    changed = true;
                }
                if remote.owner_name.is_some() && existing.owner_name != remote.owner_name {
                    existing.owner_name = remote.owner_name.clone();
                    changed = true;
                }
                if remote_updated.is_some() && existing.updated_at_ms != remote_updated {
                    existing.updated_at_ms = remote_updated;
                    changed = true;
                }
                if let Some(title) = remote_title {
                    changed |= existing.set_record_title(&title);
                }
                continue;
            }
            // 2. Respect user deletion decisions (do not zombie-reinsert).
            let dismissed = self
                .dismissed_cloud
                .iter()
                .any(|entry| entry.project_id == project_id && entry.thread_id == remote.id);
            if dismissed {
                continue;
            }
            // 3. Insert newly discovered server session as a sleeping Card.
            let title = remote_title.unwrap_or_default();
            let mut session = Session::cloud_draft(project_id);
            session.shared = is_shared;
            session.owner_user_id = remote.owner_user_id.clone();
            session.owner_name = remote.owner_name.clone();
            session.title = title;
            session.updated_at_ms = remote_updated;
            session.saved = Some(RetainedItem::Chat {
                runtime: Runtime::PUPPYONE.to_provider_id(),
                thread: Some(remote.id.clone()),
                runtime_id: Some("cloud-pi".into()),
            });
            self.cards.push(Card::of(machine.clone(), None, session));
            changed = true;
        }
        changed
    }

    fn remote_dismissed(&self, device: &str, thread: &str) -> bool {
        self.dismissed_remote
            .iter()
            .any(|(d, t)| d.eq_ignore_ascii_case(device) && t == thread)
    }

    /// A bounded history page can confirm a status row or add missing cards.
    /// It cannot remove older conversations, move a card, or replace a live draft.
    pub(super) fn merge_remote_history(
        &mut self,
        device_id: &str,
        folder_id: &str,
        history: &[crate::agent::contract::session_port::SessionSummary],
    ) -> bool {
        use crate::workspace::hosts::status_client::is_safe_opaque_session_id;

        let machine = Machine::remote(device_id);
        let hidden: std::collections::HashSet<_> = history
            .iter()
            .filter(|item| item.history_only || item.archived)
            .map(|item| item.id.as_str())
            .collect();
        let mut changed = !self
            .remove_remote_threads(device_id, |s, thread| {
                s.remote_folder.as_deref() == Some(folder_id) && hidden.contains(thread)
            })
            .is_empty();
        for item in history {
            if item.history_only
                || item.archived
                || !is_safe_opaque_session_id(&item.id)
                || self.remote_dismissed(device_id, &item.id)
            {
                continue;
            }
            let existing = self
                .cards
                .iter_mut()
                .flat_map(|c| &mut c.sessions)
                .find(|s| {
                    s.remote_device
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case(device_id))
                        && s.thread_id() == Some(&item.id)
                });
            let mut new_session = None;
            let session = match existing {
                Some(s)
                    if s.status_only()
                        && s.remote_folder
                            .as_deref()
                            .is_some_and(|id| id.eq_ignore_ascii_case(folder_id)) =>
                {
                    s
                }
                Some(_) => continue,
                None => new_session.insert(Session::remote_draft(device_id, folder_id)),
            };
            let updated = (!item.updated_at.is_empty())
                .then(|| crate::clock::date_parse(&item.updated_at))
                .flatten();
            if !session.import_name
                && (session.title.is_empty() || updated >= session.updated_at_ms)
                && let Some(title) = item
                    .title
                    .as_deref()
                    .and_then(crate::agent::contract::display_state::sanitize_session_title)
            {
                session.title = title.to_owned();
            }
            session.updated_at_ms = session.updated_at_ms.max(updated);
            let provider = item
                .provider_id
                .as_deref()
                .filter(|id| !id.trim().is_empty() && *id != STATUS_ONLY_RUNTIME);
            session.saved = Some(RetainedItem::Chat {
                runtime: provider.map(Into::into).unwrap_or_default(),
                thread: Some(item.id.clone()),
                runtime_id: provider.map(str::to_owned),
            });
            if let Some(session) = new_session {
                self.cards.push(Card::of(machine.clone(), None, session));
            }
            changed = true;
        }
        changed
    }

    /// Reconciles remote physical computer sessions from P3 (`HostStatusFeed`)
    /// into `Library` under `Machine::Remote(device_id)`.
    ///
    /// - Offline devices keep their entries in `sessions` as `Unknown`, so
    ///   they are NEVER deleted here.
    /// - The feed owns only its sleeping placeholders. It does not own the
    ///   user's retained threads, open panes or drafts.
    pub fn reconcile_remote_host_sessions(
        &mut self,
        device_id: &str,
        sessions: &[crate::workspace::hosts::status_client::RemoteSessionEntry],
        keep_missing: impl Fn(&str) -> bool,
    ) -> (bool, Vec<String>) {
        let dev_lower = device_id.to_lowercase();
        let machine = Machine::remote(dev_lower.clone());
        let mut changed = false;
        let mut present = HashSet::new();
        for remote in sessions {
            if !remote.device_id.eq_ignore_ascii_case(device_id) || remote.folder_id.is_empty() {
                continue;
            }
            if self.remote_dismissed(device_id, &remote.session_id) {
                continue;
            }
            present.insert(remote.session_id.as_str());
            let remote_title = remote
                .title
                .as_deref()
                .and_then(crate::agent::contract::display_state::sanitize_session_title)
                .map(str::to_owned);
            let updated_ms = (!remote.occurred_at.is_empty())
                .then(|| crate::clock::date_parse(&remote.occurred_at))
                .flatten();

            if let Some(existing) = self
                .cards
                .iter_mut()
                .flat_map(|c| &mut c.sessions)
                .find(|s| {
                    s.remote_device
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case(&dev_lower))
                        && s.thread_id() == Some(remote.session_id.as_str())
                })
            {
                // Status may fill a missing legacy ID, never move a conversation.
                if let Some(folder) = &existing.remote_folder {
                    if !folder.eq_ignore_ascii_case(&remote.folder_id) {
                        continue;
                    }
                } else {
                    existing.remote_folder = Some(remote.folder_id.clone());
                    changed = true;
                }
                if updated_ms.is_some() && existing.updated_at_ms != updated_ms {
                    existing.updated_at_ms = updated_ms;
                    changed = true;
                }
                if let Some(title) = remote_title {
                    changed |= existing.set_record_title(&title);
                }
                continue;
            }

            let title = remote_title.unwrap_or_default();
            let mut session = Session::remote_draft(dev_lower.clone(), remote.folder_id.clone());
            session.title = title;
            session.updated_at_ms = updated_ms;
            session.saved = Some(RetainedItem::Chat {
                runtime: Default::default(),
                thread: Some(remote.session_id.clone()),
                runtime_id: Some(STATUS_ONLY_RUNTIME.into()),
            });
            self.cards.push(Card::of(machine.clone(), None, session));
            changed = true;
        }

        let removed_ids = self.remove_remote_threads(device_id, |s, thread| {
            !present.contains(thread) && !keep_missing(&s.id) && s.status_only()
        });
        (changed || !removed_ids.is_empty(), removed_ids)
    }

    /// Removal of a machine/account is distinct from a missing status.
    pub(super) fn remove_remote_threads(
        &mut self,
        device_id: &str,
        remove: impl Fn(&Session, &str) -> bool,
    ) -> Vec<String> {
        let mut removed_ids = Vec::new();
        for card in &mut self.cards {
            if !matches!(&card.machine, Machine::Remote(d) if d.eq_ignore_ascii_case(device_id)) {
                continue;
            }
            card.sessions.retain(|s| {
                if s.thread_id().is_some_and(|thread| remove(s, thread)) {
                    removed_ids.push(s.id.clone());
                    return false;
                }
                true
            });
        }
        if !removed_ids.is_empty() {
            self.cards.retain(|c| !c.sessions.is_empty());
        }
        removed_ids
    }

    /// A peer can reveal a chat before the directory refresh. Its transport
    /// doesn't change which computer runs the chat or which card owns it.
    pub fn reconcile_local_host_sessions(
        &mut self,
        sessions: &[crate::features::hosts::LocalRemoteSessionInfo],
    ) -> bool {
        let mut changed = false;
        for info in sessions {
            if info.state == crate::workspace::hosts::status_client::RemoteSessionState::Closed {
                continue;
            }
            let updated_ms = (!info.occurred_at.is_empty())
                .then(|| crate::clock::date_parse(&info.occurred_at))
                .flatten();
            if let Some(existing) = self
                .cards
                .iter_mut()
                .filter(|c| c.machine == Machine::Local)
                .flat_map(|c| &mut c.sessions)
                .find(|s| s.thread_id() == Some(info.session_id.as_str()))
            {
                if updated_ms.is_some() && existing.updated_at_ms != updated_ms {
                    existing.updated_at_ms = updated_ms;
                    changed = true;
                }
                continue;
            }
            let mut session = Session::draft(Some(info.workspace_root.clone()));
            session.updated_at_ms = updated_ms;
            session.saved = Some(RetainedItem::Chat {
                // Status only tells us the workspace and ID. The local Host
                // will identify the Agent when the card is opened.
                runtime: Default::default(),
                thread: Some(info.session_id.clone()),
                runtime_id: None,
            });
            self.cards.push(Card::of(Machine::Local, None, session));
            changed = true;
        }
        changed
    }

    /// Finds an existing Card containing Cloud hosted `session_id` under
    /// `project_id`, or inserts a sleeping loose Card at the front (clearing
    /// any earlier dismissal so an explicit deep-link always opens).
    /// Returns `(card_id, local_session_id, changed)`.
    pub fn ensure_cloud_session_card(
        &mut self,
        project_id: &str,
        session_id: &str,
    ) -> (String, String, bool) {
        use crate::agent::contract::runtime::Runtime;
        for card in &self.cards {
            if let Some(session) = card.sessions.iter().find(|s| {
                s.cloud_project.as_deref() == Some(project_id) && s.thread_id() == Some(session_id)
            }) {
                return (card.id.clone(), session.id.clone(), false);
            }
        }
        self.dismissed_cloud
            .retain(|e| !(e.project_id == project_id && e.thread_id == session_id));
        let mut session = Session::cloud_draft(project_id);
        session.saved = Some(RetainedItem::Chat {
            runtime: Runtime::PUPPYONE.to_provider_id(),
            thread: Some(session_id.to_owned()),
            runtime_id: Some("cloud-pi".into()),
        });
        let local_id = session.id.clone();
        let card = Card::of(Machine::cloud(project_id), None, session);
        let card_id = card.id.clone();
        self.insert_first(card);
        (card_id, local_id, true)
    }

    /// Reconciles the chats a cloud computer's Host keeps for `project_id`
    /// (both the built-in PuppyOne Agent and pinned CLIs) into `Library`,
    /// keeping each chat's Agent, user-arranged Cards/Spaces, and deletion
    /// tombstones (`dismissed_cloud`).
    pub fn reconcile_cloud_computer_chats(
        &mut self,
        project_id: &str,
        chats: &[crate::agent::contract::session_port::SessionSummary],
    ) -> bool {
        use crate::agent::contract::runtime::Runtime;
        let mut changed = false;
        let machine = Machine::cloud(project_id);
        for chat in chats {
            if chat.id.trim().is_empty() {
                continue;
            }
            let Some(agent) = chat
                .provider_id
                .as_deref()
                .and_then(crate::features::cloud::agent_compute::cloud_computer_agent)
            else {
                continue;
            };
            let runtime = if crate::features::cloud::agent_compute::is_built_in_agent(&agent) {
                Runtime::PUPPYONE.to_provider_id()
            } else {
                let Some(rt) = crate::features::cloud::agent_compute::agent_runtime(&agent) else {
                    continue;
                };
                rt.to_provider_id()
            };
            let title = chat
                .title
                .as_deref()
                .and_then(crate::agent::contract::display_state::sanitize_session_title)
                .unwrap_or_default();
            let updated_ms = (!chat.updated_at.is_empty())
                .then(|| crate::clock::date_parse(&chat.updated_at))
                .flatten();
            // 1. Update an existing session in place without disturbing Card/SessionGroup order.
            if let Some(existing) = self
                .cards
                .iter_mut()
                .flat_map(|c| &mut c.sessions)
                .find(|s| {
                    s.cloud_project.as_deref() == Some(project_id)
                        && s.thread_id() == Some(chat.id.as_str())
                })
            {
                if let Some(ms) = updated_ms
                    && existing.updated_at_ms.is_none_or(|prev| ms > prev)
                {
                    existing.updated_at_ms = Some(ms);
                    changed = true;
                }
                if !title.is_empty() && existing.set_record_title(title) {
                    if let Some(RetainedItem::Chat {
                        runtime: saved_runtime,
                        runtime_id: saved_runtime_id,
                        ..
                    }) = &mut existing.saved
                    {
                        *saved_runtime = runtime.clone();
                        *saved_runtime_id = Some(agent.clone());
                    }
                    changed = true;
                }
                continue;
            }
            // 2. Respect user deletion decisions.
            let dismissed = self
                .dismissed_cloud
                .iter()
                .any(|entry| entry.project_id == project_id && entry.thread_id == chat.id);
            if dismissed {
                continue;
            }
            // 3. Insert the computer's chat as a sleeping Card.
            let mut session = Session::cloud_draft(project_id);
            session.title = title.to_owned();
            session.updated_at_ms = updated_ms;
            session.saved = Some(RetainedItem::Chat {
                runtime,
                thread: Some(chat.id.clone()),
                runtime_id: Some(agent),
            });
            self.cards.push(Card::of(machine.clone(), None, session));
            changed = true;
        }
        changed
    }

    /// Returns `true` if a different session on `machine` already owns
    /// `thread_id` (one card per thread on each machine).
    pub fn thread_owned_by_other(
        &self,
        session_id: &str,
        machine: &Machine,
        thread_id: &str,
    ) -> bool {
        if thread_id.trim().is_empty() {
            return false;
        }
        self.cards
            .iter()
            .filter(|c| &c.machine == machine)
            .flat_map(|c| &c.sessions)
            .any(|s| s.id != session_id && s.thread_id() == Some(thread_id))
    }

    /// Removes duplicate saved sessions sharing the exact same
    /// `(Machine, thread_id)` across cards, keeping the first occurrence (most
    /// recently ordered card) and pruning any card left empty.
    pub fn deduplicate_threads(&mut self) -> bool {
        let mut seen: HashSet<(Machine, String)> = HashSet::new();
        let mut duplicates: Vec<String> = Vec::new();
        for card in &self.cards {
            for session in &card.sessions {
                let Some(thread) = session.thread_id().filter(|t| !t.trim().is_empty()) else {
                    continue;
                };
                let key = (card.machine.clone(), thread.to_owned());
                if !seen.insert(key) {
                    duplicates.push(session.id.clone());
                }
            }
        }
        if duplicates.is_empty() {
            return false;
        }
        for id in duplicates {
            self.remove_session(&id);
        }
        true
    }

    /// Updates the `shared` visibility flag for a tracked Cloud task in place.
    #[allow(dead_code)]
    pub fn set_cloud_session_shared(
        &mut self,
        project_id: &str,
        thread_id: &str,
        shared: bool,
    ) -> bool {
        let mut changed = false;
        for session in self.cards.iter_mut().flat_map(|c| &mut c.sessions) {
            if session.cloud_project.as_deref() == Some(project_id)
                && session.thread_id() == Some(thread_id)
                && session.shared != shared
            {
                session.shared = shared;
                changed = true;
            }
        }
        changed
    }

    /// Removes teammate-owned Cloud tasks on `project_id` that disappeared from
    /// the server's loaded session list (for example, because their owner
    /// locked them to "Only me"). Returns the removed session ids so any open
    /// tabs can be closed cleanly.
    #[allow(dead_code)]
    pub fn prune_absent_teammate_cloud_sessions(
        &mut self,
        project_id: &str,
        current_user: &str,
        present_threads: &HashSet<&str>,
    ) -> Vec<String> {
        if current_user.is_empty() {
            return Vec::new();
        }
        let vanished: Vec<String> = self
            .cards
            .iter()
            .flat_map(|c| &c.sessions)
            .filter(|s| {
                s.cloud_project.as_deref() == Some(project_id)
                    && s.owner_user_id
                        .as_deref()
                        .is_some_and(|uid| !uid.is_empty() && uid != current_user)
                    && s.thread_id()
                        .is_some_and(|tid| !present_threads.contains(tid))
            })
            .map(|s| s.id.clone())
            .collect();
        for id in &vanished {
            self.remove_session(id);
        }
        vanished
    }
    pub fn rename_card(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        let Some(card) = self.card_mut(id) else {
            return false;
        };
        if card.single_chat().is_some() {
            return false;
        }
        let name = (!name.is_empty()).then(|| name.to_owned());
        if card.name == name {
            return false;
        }
        card.name = name;
        true
    }

    /// Session `session` joins card `card` on `at`'s edge of one of its sessions
    /// (a last column when `None`); a card it leaves empty goes. A full card or
    /// one on another machine takes nothing from another.
    pub fn move_session(&mut self, session: &str, card: &str, at: Option<(&str, Edge)>) -> bool {
        if at.is_some_and(|(target, _)| target == session) {
            return false;
        }
        let Some(source_card) = self.card_of(session) else {
            return false;
        };
        let source = source_card.id.clone();
        let source_machine = source_card.machine.clone();
        let Some(target) = self.card(card) else {
            return false;
        };
        if source != card
            && (source_machine != target.machine || target.sessions.len() >= CARD_SESSIONS)
        {
            return false;
        }
        let Some(moved) = self.take_session(session, source != card) else {
            return false;
        };
        let target = self.card_mut(card).expect("the target card is kept");
        target.put(moved, at);
        true
    }
    /// A new session in card `card`, on `at`'s edge of one of its sessions (a
    /// last column when `None`).
    pub fn add_session(&mut self, card: &str, session: Session, at: Option<(&str, Edge)>) -> bool {
        let Some(target) = self.card_mut(card) else {
            return false;
        };
        if target.sessions.len() >= CARD_SESSIONS {
            return false;
        }
        target.put(session, at);
        true
    }
    /// Session `id` leaves its card; the card goes with its last session.
    pub fn remove_session(&mut self, id: &str) -> Option<Session> {
        self.take_session(id, true)
    }
    fn take_session(&mut self, id: &str, drop_empty: bool) -> Option<Session> {
        let at = self
            .cards
            .iter()
            .position(|c| c.sessions.iter().any(|x| x.id == id))?;
        let card = &mut self.cards[at];
        let session = card.take(id)?;
        if drop_empty && card.sessions.is_empty() {
            self.cards.remove(at);
        }
        Some(session)
    }
    /// Session `id` leaves a card it shares for a card of its own in `place`
    /// (right after the card it left when that is in `place`, else first).
    /// Returns the new card.
    pub fn take_out(&mut self, id: &str, place: Option<Place>) -> Option<String> {
        self.take_out_at(id, place, CardPlacement::AfterSource)
    }

    /// Session `id` becomes a standalone card in `place` at `placement`:
    /// - When `id` shares a multi-pane card (`sessions.len() >= 2`), extracts
    ///   `id` into a brand-new standalone card inserted at `placement` (which
    ///   may anchor before/after the card it just left).
    /// - When `id` is already alone in its card, repositions that existing card
    ///   to `(place, placement)` without minting a new card ID (returning `None`
    ///   if the position and place are unchanged).
    ///
    /// Rejects cross-machine moves and unknown/foreign Spaces.
    pub fn take_out_at(
        &mut self,
        id: &str,
        place: Option<Place>,
        placement: CardPlacement,
    ) -> Option<String> {
        let source = self.card_of(id)?;
        let (source_id, home, source_len) =
            (source.id.clone(), source.place(), source.sessions.len());
        let place = place.unwrap_or_else(|| home.clone());
        if place.machine != home.machine {
            return None;
        }
        if place.space.as_ref().is_some_and(|s| {
            self.space(s)
                .is_none_or(|space| space.machine != place.machine)
        }) {
            return None;
        }
        if source_len < 2 {
            // Standalone card dragged to a slot in the sidebar: reposition in
            // place (no-op when anchored to itself or `AfterSource` in same place).
            let self_anchor = matches!(
                &placement,
                CardPlacement::Before(anchor) | CardPlacement::After(anchor)
                    if anchor == &source_id
            );
            if self_anchor || (matches!(placement, CardPlacement::AfterSource) && place == home) {
                return None;
            }
            let before_order: Vec<String> = self.rows(&place).map(|c| c.id.clone()).collect();
            let mut card = self.remove(&source_id)?;
            card.space = place.space.clone();
            self.insert_at_placement(card, &placement, None, false);
            let after_order: Vec<String> = self.rows(&place).map(|c| c.id.clone()).collect();
            if place == home && before_order == after_order {
                return None;
            }
            return Some(source_id);
        }
        let session = self.remove_session(id)?;
        let card = Card::of(place.machine.clone(), place.space.clone(), session);
        let new = card.id.clone();
        self.insert_at_placement(card, &placement, Some(&source_id), place == home);
        Some(new)
    }
    /// Card `source`'s sessions join card `target`, split as they were, on
    /// `at`'s edge of one of its sessions (a last column when `None`), and
    /// `source` goes. A card that would overflow takes nothing.
    pub fn merge(&mut self, source: &str, target: &str, at: Option<(&str, Edge)>) -> bool {
        if source == target {
            return false;
        }
        let (Some(from), Some(into)) = (self.card(source), self.card(target)) else {
            return false;
        };
        if from.machine != into.machine || from.sessions.len() + into.sessions.len() > CARD_SESSIONS
        {
            return false;
        }
        let Some(from) = self.remove(source) else {
            return false;
        };
        let into = self.card_mut(target).expect("the target card is kept");
        into.take_in(from, at);
        true
    }

    /// A new SessionGroup named `name`, first among the computer's session groups.
    pub fn add_session_group(&mut self, machine: Machine, name: String) -> String {
        let id = new_id();
        let at = self
            .spaces
            .iter()
            .position(|s| s.machine == machine)
            .unwrap_or(self.spaces.len());
        self.spaces.insert(
            at,
            SessionGroup {
                id: id.clone(),
                name,
                machine,
                folded: false,
            },
        );
        id
    }
    /// SessionGroup `id` folds to its heading, or opens again. Returns whether it
    /// changed.
    pub fn fold_session_group(&mut self, id: &str, folded: bool) -> bool {
        match self.spaces.iter_mut().find(|s| s.id == id) {
            Some(space) if space.folded != folded => {
                space.folded = folded;
                true
            }
            _ => false,
        }
    }
    pub fn rename_session_group(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        match self.spaces.iter_mut().find(|s| s.id == id) {
            Some(space) if !name.is_empty() && space.name != name => {
                space.name = name.to_owned();
                true
            }
            _ => false,
        }
    }

    /// Removes card `id` from the sidebar. Remote conversations remember their
    /// thread id silently so server polling does not re-insert them.
    pub fn remove_card(&mut self, id: &str) -> bool {
        let Some(card) = self.remove(id) else {
            return false;
        };
        self.remember_removed_sessions(&card);
        true
    }
    /// Removes a deleted Cloud Computer's spaces, cards, custom appearance
    /// identity, and dismissed-session tombstones, returning removed cards so
    /// the caller can close any open tabs belonging to them.
    pub fn remove_cloud_machine(&mut self, project_id: &str) -> Vec<Card> {
        let machine = Machine::Cloud(project_id.to_owned());
        self.spaces.retain(|s| s.machine != machine);
        let (removed, kept): (Vec<Card>, Vec<Card>) = std::mem::take(&mut self.cards)
            .into_iter()
            .partition(|c| c.machine == machine);
        self.cards = kept;
        self.computer_identities.remove(project_id);
        self.unsynced_appearances.remove(project_id);
        self.dismissed_cloud
            .retain(|entry| entry.project_id != project_id);
        removed
    }

    /// Removes a SessionGroup and all of its cards from the sidebar.
    pub fn remove_session_group(&mut self, id: &str) -> bool {
        let Some(at) = self.spaces.iter().position(|s| s.id == id) else {
            return false;
        };
        self.spaces.remove(at);
        let (removed, kept): (Vec<Card>, Vec<Card>) = std::mem::take(&mut self.cards)
            .into_iter()
            .partition(|c| c.space.as_deref() == Some(id));
        self.cards = kept;
        for card in &removed {
            self.remember_removed_sessions(card);
        }
        true
    }
    fn remember_removed_sessions(&mut self, card: &Card) {
        for session in &card.sessions {
            if let (Some(device), Some(thread)) = (&session.remote_device, session.thread_id())
                && !self.remote_dismissed(device, thread)
            {
                self.dismissed_remote
                    .insert(0, (device.clone(), thread.to_owned()));
            }
            if let (Some(project_id), Some(thread_id)) =
                (session.cloud_project.as_deref(), session.thread_id())
                && !self
                    .dismissed_cloud
                    .iter()
                    .any(|entry| entry.project_id == project_id && entry.thread_id == thread_id)
            {
                self.dismissed_cloud.insert(
                    0,
                    DismissedCloudSession {
                        project_id: project_id.to_owned(),
                        thread_id: thread_id.to_owned(),
                    },
                );
            }
        }
        self.dismissed_cloud.truncate(DISMISSED_LIMIT);
        self.dismissed_remote.truncate(DISMISSED_LIMIT);
    }
}

/// Version 1: one session per row ("element").
pub(super) mod legacy {
    use super::*;
    #[derive(Deserialize)]
    struct Element {
        id: String,
        #[serde(default)]
        machine: Machine,
        #[serde(default)]
        space: Option<String>,
        #[serde(default)]
        folder: Option<PathBuf>,
        #[serde(default)]
        title: String,
        #[serde(default)]
        chat: Option<RetainedItem>,
    }
    impl Element {
        fn into_card(self) -> super::Card {
            let mut card = super::Card::of(
                self.machine,
                self.space,
                super::Session {
                    id: new_id(),
                    folder: self.folder,
                    cloud_project: None,
                    remote_device: None,
                    remote_folder: None,
                    shared: false,
                    owner_user_id: None,
                    owner_name: None,
                    title: self.title,
                    import_name: false,
                    updated_at_ms: None,
                    sent_order: None,
                    saved: self.chat,
                },
            );
            card.id = self.id;
            card
        }
    }
    #[derive(Deserialize)]
    pub(in crate::app::sessions) struct Library {
        #[serde(default)]
        spaces: Vec<super::SessionGroup>,
        #[serde(default)]
        elements: Vec<Element>,
    }
    impl Library {
        pub(in crate::app::sessions) fn into_cards(self) -> super::Library {
            super::Library {
                version: VERSION,
                spaces: self.spaces,
                cards: self.elements.into_iter().map(Element::into_card).collect(),
                ..Default::default()
            }
        }
    }
}

fn new_card_id() -> String {
    // Paired offscreen captures have independent, temporary libraries. Give
    // their cards identical inputs even when a style draws the opaque ID.
    #[cfg(feature = "dev-capture")]
    if std::env::var_os("PUPPYONE_CAPTURE_CARD_IDS").is_some()
        && std::env::var_os("PUPPYONE_SCREENSHOT").is_some()
        && std::env::var_os("PUPPYONE_RUST_DATA_DIR").is_some()
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        return uuid::Uuid::from_u128(NEXT.fetch_add(1, Ordering::Relaxed).into()).to_string();
    }
    new_id()
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/sessions/library.rs"]
mod unit_tests;
