//! How the user arranged their sessions, as the session store saves it:
//! each machine's Spaces and loose cards, in the order the user left them.
//! A card is a workspace: the sessions (Agent
//! conversations and terminals) it shows side by side, left to right. A session's folder is one of its own
//! facts; it never decides where the session sits.
use super::arrangement::Arrangement;
use crate::features::agent_bench::{Edge, MAX_PANES, RetainedItem};
use crate::ui::components::ComputerIdentity;
use crate::workspace::cloud::catalog::CloudEntry;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
};

/// The saved state's key in the UI state store.
pub(super) const STORE_KEY: &str = "__puppytwo_sidebar_library__";
pub(super) const VERSION: u8 = 3;
/// Removed cloud session identifiers remembered so server polling never resurrects them.
const DISMISSED_CLOUD_LIMIT: usize = 500;
/// Sessions one card shows side by side: as many as its panes.
pub const CARD_SESSIONS: usize = MAX_PANES;

/// The computer a session runs on (`This Mac`, `Personal Machine`,
/// `<Team> Machine`, or `Other Machine`), shared directly with IDE View.
pub type Machine = crate::workspace::machine::MachineId;

/// A group of cards the user made and named inside a [`Machine`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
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
    /// Whether this local session on `This Mac` was initiated by another computer over Channel 1.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub remote_initiated: bool,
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
    /// Last activity timestamp (Unix epoch milliseconds), populated from Cloud
    /// session metadata, imported history, and live local turns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at_ms: Option<i64>,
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
            cloud_project: None,
            remote_device: None,
            remote_folder: None,
            remote_initiated: false,
            shared: false,
            owner_user_id: None,
            owner_name: None,
            title: String::new(),
            updated_at_ms: None,
            saved: None,
        }
    }
    pub fn cloud_draft(project_id: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            folder: None,
            cloud_project: Some(project_id.into()),
            remote_device: None,
            remote_folder: None,
            remote_initiated: false,
            shared: false,
            owner_user_id: None,
            owner_name: None,
            title: String::new(),
            updated_at_ms: None,
            saved: None,
        }
    }
    pub fn remote_draft(device_id: impl Into<String>, folder_id: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            folder: None,
            cloud_project: None,
            remote_device: Some(device_id.into()),
            remote_folder: Some(folder_id.into()),
            remote_initiated: false,
            shared: false,
            owner_user_id: None,
            owner_name: None,
            title: String::new(),
            updated_at_ms: None,
            saved: None,
        }
    }
    pub fn machine(&self) -> Machine {
        if let Some(project_id) = &self.cloud_project {
            Machine::cloud(project_id.clone())
        } else if let Some(device_id) = &self.remote_device {
            Machine::remote(device_id.clone())
        } else {
            Machine::Local
        }
    }
    pub fn thread_id(&self) -> Option<&str> {
        match &self.saved {
            Some(RetainedItem::Chat { thread, .. }) => thread.as_deref(),
            _ => None,
        }
    }
    pub fn is_draft(&self) -> bool {
        self.saved.is_none()
    }
    /// A terminal: a process, closed with its tab.
    pub fn is_terminal(&self) -> bool {
        matches!(self.saved, Some(RetainedItem::Terminal { .. }))
    }
}

/// One row: a workspace showing its sessions split as the user arranged them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    #[serde(default)]
    pub machine: Machine,
    #[serde(default)]
    pub space: Option<String>,
    /// The name the user gave it; otherwise it goes by its first session's.
    #[serde(default)]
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
            id: new_id(),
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
    /// Its name, or its first named session's; `None` for new conversations only.
    pub fn title(&self) -> Option<&str> {
        self.name.as_deref().or_else(|| {
            self.sessions
                .iter()
                .map(|c| c.title.trim())
                .find(|t| !t.is_empty())
        })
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
    pub spaces: Vec<Space>,
    /// Every place's cards, each place in its own order.
    #[serde(default)]
    pub cards: Vec<Card>,
    /// Removed cloud conversations suppressed from future server reconciliation.
    #[serde(default)]
    pub dismissed_cloud: Vec<DismissedCloudSession>,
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
fn first_unused<T: Copy + Eq + std::hash::Hash>(
    palette: &[T],
    preferred: T,
    used: &mut HashSet<T>,
) -> T {
    if palette.iter().all(|item| used.contains(item)) {
        used.retain(|item| !palette.contains(item));
    }
    let start = palette
        .iter()
        .position(|item| *item == preferred)
        .unwrap_or(0);
    let pick = (0..palette.len())
        .map(|step| palette[(start + step) % palette.len()])
        .find(|item| !used.contains(item))
        .unwrap_or(preferred);
    used.insert(pick);
    pick
}

impl Library {
    pub fn set_computer_identity(&mut self, key: String, mut identity: ComputerIdentity) {
        identity.name = identity
            .name
            .map(|n| n.trim().to_owned())
            .filter(|n| !n.is_empty());
        self.computer_identities.insert(key, identity);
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
        let mut changed = false;
        for entry in entries {
            if self.unsynced_appearances.contains(&entry.id) {
                continue;
            }
            let Some(appearance) = entry.appearance.as_ref() else {
                if entry.can_rename && self.computer_identities.contains_key(&entry.id) {
                    self.unsynced_appearances.insert(entry.id.clone());
                    changed = true;
                }
                continue;
            };
            let existing = self.computer_identities.get(&entry.id);
            let hydrated = ComputerIdentity::from_cloud_appearance(&entry.id, appearance, existing);
            if existing != Some(&hydrated) {
                self.computer_identities.insert(entry.id.clone(), hydrated);
                changed = true;
            }
        }
        changed |= self.choose_default_identities(entries);
        changed
    }

    /// Gives every listed Cloud Machine without a look of its own a default
    /// that no other listed machine wears: its stable hashed color and shape
    /// when free, else the next free one in palette order. Machines are taken
    /// oldest first (ids sort by creation), so a new machine never repaints the
    /// existing ones. Colors repeat only once all of them are in use.
    fn choose_default_identities(&mut self, entries: &[CloudEntry]) -> bool {
        use crate::ui::components::{COMPUTER_COLORS, ComputerShape};
        let mut ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut colors = HashSet::new();
        let mut shapes = HashSet::new();
        for identity in ids
            .iter()
            .filter_map(|id| self.computer_identities.get(*id))
        {
            colors.insert(identity.color);
            shapes.insert(identity.shape);
        }
        let mut defaults = HashMap::new();
        for id in ids {
            if self.computer_identities.contains_key(id) {
                continue;
            }
            let mut identity = ComputerIdentity::cloud_deterministic(id);
            identity.color = first_unused(&COMPUTER_COLORS[1..], identity.color, &mut colors);
            identity.shape = first_unused(
                &ComputerShape::CLOUD_PICKER_ORDER,
                identity.shape,
                &mut shapes,
            );
            defaults.insert(id.to_owned(), identity);
        }
        if defaults == self.default_identities.0 {
            return false;
        }
        self.default_identities.0 = defaults;
        true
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
        let local = self
            .computer_identities
            .get("local")
            .cloned()
            .unwrap_or_else(ComputerIdentity::local_default);
        let mut resolved = HashMap::with_capacity(cloud_ids.len() + 1);
        resolved.insert("local".to_owned(), local);
        for id in cloud_ids {
            let identity = self
                .computer_identities
                .get(*id)
                .or_else(|| self.default_identities.0.get(*id))
                .cloned()
                .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(id));
            resolved.insert((*id).to_owned(), identity);
        }
        resolved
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

    /// Cards whose Space is gone fall back to their machine's loose cards.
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
    pub fn space(&self, id: &str) -> Option<&Space> {
        self.spaces.iter().find(|s| s.id == id)
    }
    /// A place's cards, in order.
    pub fn rows<'a>(&'a self, place: &'a Place) -> impl Iterator<Item = &'a Card> + 'a {
        self.cards.iter().filter(move |c| c.place() == *place)
    }
    /// A machine's Spaces, in order.
    pub fn spaces_of<'a>(&'a self, machine: &'a Machine) -> impl Iterator<Item = &'a Space> + 'a {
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
    /// when rejected (cross-machine / invalid Space) or when order and place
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
    /// - Sessions already tracked in any active Card (loose, inside a Space, or
    ///   inside a multi-pane split Card) keep their user-chosen position and
    ///   only refresh their `shared` flag and title.
    /// - Sessions the user removed stay dismissed.
    /// - New server sessions join as sleeping loose Cards under that Cloud Machine.
    pub fn reconcile_cloud_sessions(
        &mut self,
        project_id: &str,
        sessions: &[crate::workspace::cloud::agent::Session],
    ) -> bool {
        use crate::agent::connections::legacy_runtime_registry::Runtime;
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
            // 1. Update any existing active session in place without disturbing its Card/Space.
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
                if let Some(title) = remote_title
                    && existing.title != title
                {
                    existing.title = title.clone();
                    if let Some(RetainedItem::Chat {
                        title: saved_title, ..
                    }) = &mut existing.saved
                    {
                        *saved_title = title;
                    }
                    changed = true;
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
            session.title = title.clone();
            session.updated_at_ms = remote_updated;
            session.saved = Some(RetainedItem::Chat {
                runtime: Runtime::PUPPYONE.to_provider_id(),
                thread: Some(remote.id.clone()),
                title,
                runtime_id: Some("cloud-pi".into()),
            });
            self.cards.push(Card::of(machine.clone(), None, session));
            changed = true;
        }
        changed
    }

    /// Reconciles remote physical computer sessions from P3 (`HostStatusFeed`)
    /// into `Library` under `Machine::Remote(device_id)`.
    ///
    /// - Offline devices keep their entries in `sessions` as `Unknown`, so
    ///   they are NEVER deleted here.
    /// - Only sessions removed from `RemoteStatusStore` (via `Closed` or a
    ///   `complete: true` snapshot) are pruned.
    pub fn reconcile_remote_host_sessions(
        &mut self,
        device_id: &str,
        sessions: &[crate::workspace::hosts::status_client::RemoteSessionEntry],
    ) -> (bool, Vec<String>) {
        use crate::agent::connections::legacy_runtime_registry::Runtime;
        let dev_lower = device_id.to_lowercase();
        let machine = Machine::remote(dev_lower.clone());
        let mut changed = false;
        let present: HashSet<&str> = sessions.iter().map(|s| s.session_id.as_str()).collect();

        for remote in sessions {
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
                if existing.remote_folder.as_deref() != Some(remote.folder_id.as_str()) {
                    existing.remote_folder = Some(remote.folder_id.clone());
                    changed = true;
                }
                if updated_ms.is_some() && existing.updated_at_ms != updated_ms {
                    existing.updated_at_ms = updated_ms;
                    changed = true;
                }
                if let Some(title) = remote_title
                    && existing.title != title
                {
                    existing.title = title.clone();
                    if let Some(RetainedItem::Chat {
                        title: saved_title, ..
                    }) = &mut existing.saved
                    {
                        *saved_title = title;
                    }
                    changed = true;
                }
                continue;
            }

            let title = remote_title.unwrap_or_default();
            let mut session = Session::remote_draft(dev_lower.clone(), remote.folder_id.clone());
            session.title = title.clone();
            session.updated_at_ms = updated_ms;
            session.saved = Some(RetainedItem::Chat {
                runtime: Runtime::PUPPYONE.to_provider_id(),
                thread: Some(remote.session_id.clone()),
                title,
                runtime_id: Some("remote-host".into()),
            });
            self.cards.push(Card::of(machine.clone(), None, session));
            changed = true;
        }

        // Remove sleeping remote sessions that the server confirmed closed/absent.
        let mut removed_ids = Vec::new();
        for card in &mut self.cards {
            if !matches!(&card.machine, Machine::Remote(d) if d.eq_ignore_ascii_case(&dev_lower)) {
                continue;
            }
            let before = card.sessions.len();
            card.sessions.retain(|s| {
                let keep = match s.thread_id() {
                    Some(tid) => present.contains(tid),
                    None => true, // keep brand-new unsent remote draft
                };
                if !keep {
                    removed_ids.push(s.id.clone());
                }
                keep
            });
            if card.sessions.len() != before {
                changed = true;
            }
        }
        let before_cards = self.cards.len();
        self.cards.retain(|c| !c.sessions.is_empty());
        if self.cards.len() != before_cards {
            changed = true;
        }
        (changed, removed_ids)
    }

    /// Reconciles local sessions on `This Mac` that were initiated by another
    /// computer over Channel 1 (`HOST_VIRTUAL_WINDOW_ID`), without stealing focus.
    pub fn reconcile_local_remote_initiated_sessions(
        &mut self,
        sessions: &[crate::features::hosts::LocalRemoteSessionInfo],
    ) -> bool {
        use crate::agent::connections::legacy_runtime_registry::Runtime;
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
                if !existing.remote_initiated {
                    existing.remote_initiated = true;
                    changed = true;
                }
                if updated_ms.is_some() && existing.updated_at_ms != updated_ms {
                    existing.updated_at_ms = updated_ms;
                    changed = true;
                }
                continue;
            }
            let mut session = Session::draft(Some(info.workspace_root.clone()));
            session.remote_initiated = true;
            session.updated_at_ms = updated_ms;
            session.saved = Some(RetainedItem::Chat {
                runtime: Runtime::PUPPYONE.to_provider_id(),
                thread: Some(info.session_id.clone()),
                title: String::new(),
                runtime_id: Some("puppyone-agent".into()),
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
        use crate::agent::connections::legacy_runtime_registry::Runtime;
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
            title: String::new(),
            runtime_id: Some("cloud-pi".into()),
        });
        let local_id = session.id.clone();
        let card = Card::of(Machine::cloud(project_id), None, session);
        let card_id = card.id.clone();
        self.insert_first(card);
        (card_id, local_id, true)
    }

    /// Reconciles locally catalogued Cloud **Personal BYO** sessions for
    /// `project_id` into `Library`, preserving each session's real CLI runtime
    /// (`Codex` / `Claude` / `OpenCode` / `Pi`), user-arranged Cards/Spaces,
    /// and deletion tombstones (`dismissed_cloud`).
    pub fn reconcile_cloud_byo_sessions(
        &mut self,
        project_id: &str,
        byo_sessions: &[crate::features::cloud::ByoSessionSummary],
    ) -> bool {
        let mut changed = false;
        let machine = Machine::cloud(project_id);
        for summary in byo_sessions {
            if summary.session_id.trim().is_empty() {
                continue;
            }
            let title = summary.title.trim();
            let runtime = crate::features::cloud::cli_runtime(summary.cli).to_provider_id();
            let updated_ms = (summary.updated_at_ms > 0).then_some(summary.updated_at_ms);
            // 1. Update existing session in place without disturbing Card/Space order.
            if let Some(existing) = self
                .cards
                .iter_mut()
                .flat_map(|c| &mut c.sessions)
                .find(|s| {
                    s.cloud_project.as_deref() == Some(project_id)
                        && s.thread_id() == Some(summary.session_id.as_str())
                })
            {
                if let Some(ms) = updated_ms
                    && existing.updated_at_ms.is_none_or(|prev| ms > prev)
                {
                    existing.updated_at_ms = Some(ms);
                    changed = true;
                }
                if !title.is_empty() && existing.title != title {
                    existing.title = title.to_owned();
                    if let Some(RetainedItem::Chat {
                        title: saved_title,
                        runtime: saved_runtime,
                        runtime_id: saved_runtime_id,
                        ..
                    }) = &mut existing.saved
                    {
                        *saved_title = title.to_owned();
                        *saved_runtime = runtime.clone();
                        *saved_runtime_id = Some(summary.runtime_id.clone());
                    }
                    changed = true;
                }
                continue;
            }
            // 2. Respect user deletion decisions.
            let dismissed = self.dismissed_cloud.iter().any(|entry| {
                entry.project_id == project_id && entry.thread_id == summary.session_id
            });
            if dismissed {
                continue;
            }
            // 3. Insert newly recovered Personal BYO session as a sleeping Card.
            let mut session = Session::cloud_draft(project_id);
            session.title = title.to_owned();
            session.updated_at_ms = updated_ms;
            session.saved = Some(RetainedItem::Chat {
                runtime,
                thread: Some(summary.session_id.clone()),
                title: title.to_owned(),
                runtime_id: Some(summary.runtime_id.clone()),
            });
            self.cards.push(Card::of(machine.clone(), None, session));
            changed = true;
        }
        changed
    }

    /// Returns `true` if a different session on `machine` already owns
    /// `thread_id` (`src/app/ARCHITECTURE.md` §1.6: 1:1 Card-to-thread
    /// ownership invariant).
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

    /// A new Space named `name`, first among the machine's Spaces.
    pub fn add_space(&mut self, machine: Machine, name: String) -> String {
        let id = new_id();
        let at = self
            .spaces
            .iter()
            .position(|s| s.machine == machine)
            .unwrap_or(self.spaces.len());
        self.spaces.insert(
            at,
            Space {
                id: id.clone(),
                name,
                machine,
                folded: false,
            },
        );
        id
    }
    /// Space `id` folds to its heading, or opens again. Returns whether it
    /// changed.
    pub fn fold_space(&mut self, id: &str, folded: bool) -> bool {
        match self.spaces.iter_mut().find(|s| s.id == id) {
            Some(space) if space.folded != folded => {
                space.folded = folded;
                true
            }
            _ => false,
        }
    }
    pub fn rename_space(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        match self.spaces.iter_mut().find(|s| s.id == id) {
            Some(space) if !name.is_empty() && space.name != name => {
                space.name = name.to_owned();
                true
            }
            _ => false,
        }
    }

    /// Removes card `id` from the sidebar; cloud conversations remember their
    /// thread id silently so server polling does not re-insert them.
    pub fn remove_card(&mut self, id: &str) -> bool {
        let Some(card) = self.remove(id) else {
            return false;
        };
        self.dismiss_cloud_sessions(&card);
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

    /// Removes a Space and all of its cards from the sidebar.
    pub fn remove_space(&mut self, id: &str) -> bool {
        let Some(at) = self.spaces.iter().position(|s| s.id == id) else {
            return false;
        };
        self.spaces.remove(at);
        let (removed, kept): (Vec<Card>, Vec<Card>) = std::mem::take(&mut self.cards)
            .into_iter()
            .partition(|c| c.space.as_deref() == Some(id));
        self.cards = kept;
        for card in &removed {
            self.dismiss_cloud_sessions(card);
        }
        true
    }
    fn dismiss_cloud_sessions(&mut self, card: &Card) {
        for session in &card.sessions {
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
        self.dismissed_cloud.truncate(DISMISSED_CLOUD_LIMIT);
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
                    remote_initiated: false,
                    shared: false,
                    owner_user_id: None,
                    owner_name: None,
                    title: self.title,
                    updated_at_ms: None,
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
        spaces: Vec<super::Space>,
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

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::app::sessions::arrangement::Arrangement;

    fn session(title: &str) -> Session {
        let mut c = Session::draft(None);
        c.title = title.into();
        c.saved = Some(RetainedItem::Chat {
            runtime: Runtime::from_static("codex").to_provider_id(),
            thread: Some(format!("thread-{title}")),
            title: title.into(),
            runtime_id: Some("codex".into()),
        });
        c
    }
    fn card(title: &str) -> Card {
        Card::of(Machine::Local, None, session(title))
    }
    fn titles(library: &Library, place: &Place) -> Vec<String> {
        library
            .rows(place)
            .map(|c| c.title().unwrap_or_default().to_owned())
            .collect()
    }
    fn sessions(library: &Library, card: &str) -> Vec<String> {
        library
            .card(card)
            .unwrap()
            .sessions
            .iter()
            .map(|c| c.title.clone())
            .collect()
    }

    #[test]
    fn new_cards_come_first_in_their_place() {
        let mut l = Library::default();
        l.insert_first(card("a"));
        l.insert_first(card("b"));
        let space = l.add_space(Machine::Local, "work".into());
        let mut c = card("c");
        c.space = Some(space.clone());
        l.insert_first(c);
        let loose = Place::loose(Machine::Local);
        assert_eq!(titles(&l, &loose), ["b", "a"]);
        let in_space = Place {
            machine: Machine::Local,
            space: Some(space),
        };
        assert_eq!(titles(&l, &in_space), ["c"]);
    }

    #[test]
    fn card_tracks_auto_summarized_session_title_until_manually_renamed() {
        let mut l = Library::default();
        let c = card("?");
        let card_id = c.id.clone();
        l.insert_first(c);
        assert_eq!(l.card(&card_id).unwrap().title(), Some("?"));

        // Async auto-summary updates session.title -> sidebar card title updates live.
        l.card_mut(&card_id).unwrap().sessions[0].title = "排查 OAuth 刷新死锁".into();
        assert_eq!(
            l.card(&card_id).unwrap().title(),
            Some("排查 OAuth 刷新死锁")
        );

        // Once the user renames the card manually, subsequent session title changes
        // never override the manual card name.
        assert!(l.rename_card(&card_id, "登录死锁专项"));
        assert_eq!(l.card(&card_id).unwrap().title(), Some("登录死锁专项"));
        l.card_mut(&card_id).unwrap().sessions[0].title = "Another auto title".into();
        assert_eq!(l.card(&card_id).unwrap().title(), Some("登录死锁专项"));
    }

    #[test]
    fn cards_move_between_places_and_before_others() {
        let mut l = Library::default();
        let space = l.add_space(Machine::Local, "work".into());
        let (a, b, c) = (card("a"), card("b"), card("c"));
        let (ia, ib, ic) = (a.id.clone(), b.id.clone(), c.id.clone());
        l.insert_first(c);
        l.insert_first(b);
        l.insert_first(a);
        let loose = Place::loose(Machine::Local);
        let in_space = Place {
            machine: Machine::Local,
            space: Some(space.clone()),
        };
        assert!(l.move_to(&ic, loose.clone(), Some(&ia)));
        assert_eq!(titles(&l, &loose), ["c", "a", "b"]);
        assert!(l.move_to(&ia, in_space.clone(), None));
        assert!(l.move_to(&ib, in_space.clone(), Some(&ia)));
        assert_eq!(titles(&l, &in_space), ["b", "a"]);
        assert!(l.move_to(&ib, loose.clone(), None));
        assert_eq!(titles(&l, &loose), ["b", "c"]);
        let nowhere = Place {
            machine: Machine::Local,
            space: Some("missing".into()),
        };
        assert!(!l.move_to(&ib, nowhere, None));
    }

    #[test]
    fn sessions_team_up_rearrange_and_come_out() {
        let mut l = Library::default();
        let (a, b, c) = (card("a"), card("b"), card("c"));
        let (ia, ib, ic) = (a.id.clone(), b.id.clone(), c.id.clone());
        let session_b = b.sessions[0].id.clone();
        l.insert_first(c);
        l.insert_first(b);
        l.insert_first(a);
        // Card b's session joins card a, and card b goes.
        assert!(l.merge(&ib, &ia, None));
        assert!(l.card(&ib).is_none());
        assert_eq!(sessions(&l, &ia), ["a", "b"]);
        // Card c's session moves in on b's left; c, left empty, goes.
        let session_c = l.card(&ic).unwrap().sessions[0].id.clone();
        assert!(l.move_session(&session_c, &ia, Some((&session_b, Edge::Left))));
        assert!(l.card(&ic).is_none());
        assert_eq!(sessions(&l, &ia), ["a", "c", "b"]);
        // Rearranged within the card: b under c, then c last again.
        assert!(l.move_session(&session_b, &ia, Some((&session_c, Edge::Bottom))));
        assert_eq!(sessions(&l, &ia), ["a", "c", "b"]);
        assert!(matches!(
            l.card(&ia).unwrap().layout(),
            Arrangement::Split { ref parts, .. } if parts.len() == 2
        ));
        assert!(l.move_session(&session_b, &ia, Some((&session_c, Edge::Left))));
        assert_eq!(sessions(&l, &ia), ["a", "b", "c"]);
        // Nothing lands on itself.
        assert!(!l.move_session(&session_b, &ia, Some((&session_b, Edge::Top))));
        // Taken out: a card of its own right after the one it left.
        let out = l.take_out(&session_b, None).unwrap();
        assert_eq!(sessions(&l, &ia), ["a", "c"]);
        let loose = Place::loose(Machine::Local);
        assert_eq!(titles(&l, &loose), ["a", "b"]);
        assert_eq!(sessions(&l, &out), ["b"]);
        // A session alone in its card has nothing to come out of.
        assert!(l.take_out(&session_b, None).is_none());
        // A full card takes no more.
        for n in 0..4 {
            assert!(l.add_session(&ia, session(&format!("n{n}")), None));
        }
        assert!(!l.add_session(&ia, session("too many"), None));
        assert!(!l.merge(&out, &ia, None));
    }

    #[test]
    fn removing_card_and_space_drops_them_directly() {
        let mut l = Library::default();
        let space = l.add_space(Machine::Local, "work".into());
        let other = l.add_space(Machine::Local, "home".into());
        let mut a = card("a");
        a.space = Some(space.clone());
        let ia = a.id.clone();
        l.insert_first(a);
        let mut b = card("b");
        b.space = Some(other.clone());
        l.insert_first(b);
        l.insert_first(Card::of(
            Machine::Local,
            Some(other.clone()),
            Session::draft(None),
        ));

        assert!(l.remove_card(&ia));
        assert!(l.card(&ia).is_none());
        assert!(!l.remove_card(&ia));
        assert!(l.remove_space(&other));
        assert_eq!(l.spaces.len(), 1);
        assert!(l.cards.is_empty(), "the Space's cards leave with it");
        assert!(l.dismissed_cloud.is_empty());
    }

    #[test]
    fn cloud_and_local_machines_keep_independent_spaces_and_cards() {
        let mut l = Library::default();
        let personal = Machine::cloud("org-personal");
        let team = Machine::cloud("org-team");

        let local_space = l.add_space(Machine::Local, "Local work".into());
        let cloud_space = l.add_space(personal.clone(), "Cloud sprint".into());
        let team_space = l.add_space(team.clone(), "Team launch".into());

        let local_card = Card::of(Machine::Local, Some(local_space.clone()), session("l1"));
        let cloud_session = {
            let mut s = Session::cloud_draft("proj-1");
            s.title = "c1".into();
            s.saved = session("c1").saved;
            s
        };
        let cloud_card = Card::of(personal.clone(), Some(cloud_space.clone()), cloud_session);
        let local_id = local_card.id.clone();
        let cloud_id = cloud_card.id.clone();
        l.insert_first(local_card);
        l.insert_first(cloud_card);

        assert_eq!(l.spaces_of(&Machine::Local).count(), 1);
        assert_eq!(l.spaces_of(&personal).count(), 1);
        assert_eq!(l.spaces_of(&team).count(), 1);
        assert_eq!(l.spaces_of(&personal).next().unwrap().name, "Cloud sprint");
        assert_eq!(l.spaces_of(&team).next().unwrap().name, "Team launch");

        // Cards cannot be moved or merged across different Machines.
        assert!(!l.move_to(
            &local_id,
            Place {
                machine: personal.clone(),
                space: Some(cloud_space.clone()),
            },
            None,
        ));
        assert!(!l.move_to(
            &cloud_id,
            Place {
                machine: team.clone(),
                space: Some(team_space),
            },
            None,
        ));
        assert!(!l.merge(&local_id, &cloud_id, None));

        // Moving within the same Cloud Machine works identically to Local.
        assert!(l.move_to(&cloud_id, Place::loose(personal.clone()), None));
        assert_eq!(l.card(&cloud_id).unwrap().space, None);
        assert_eq!(l.card(&cloud_id).unwrap().machine, personal);

        // `move_session` and `take_out_at` also enforce the same-machine invariant.
        let local_session_id = l.card(&local_id).unwrap().sessions[0].id.clone();
        let cloud_session_id = l.card(&cloud_id).unwrap().sessions[0].id.clone();
        assert!(!l.move_session(&local_session_id, &cloud_id, None));
        assert!(!l.move_session(&cloud_session_id, &local_id, None));
        assert!(
            l.take_out_at(
                &cloud_session_id,
                Some(Place::loose(Machine::Local)),
                CardPlacement::Last,
            )
            .is_none()
        );
    }

    #[test]
    fn take_out_at_inserts_between_cards_and_repositions_standalone_cards() {
        let mut l = Library::default();
        let loose = Place::loose(Machine::Local);
        let (a, b, c, d) = (card("a"), card("b"), card("c"), card("d"));
        let (ia, ib, ic, id) = (a.id.clone(), b.id.clone(), c.id.clone(), d.id.clone());
        let session_b = b.sessions[0].id.clone();
        l.insert_first(d);
        l.insert_first(c);
        l.insert_first(b);
        l.insert_first(a);
        // Combine `b` into `a` -> `[a+b, c, d]`.
        assert!(l.merge(&ib, &ia, None));
        assert_eq!(titles(&l, &loose), ["a", "c", "d"]);

        // Extract `b` BEFORE `d` (between `c` and `d`) -> `[a, c, b, d]`.
        let new_b = l
            .take_out_at(
                &session_b,
                Some(loose.clone()),
                CardPlacement::Before(id.clone()),
            )
            .unwrap();
        assert_ne!(new_b, ia);
        assert_eq!(titles(&l, &loose), ["a", "c", "b", "d"]);
        assert_eq!(sessions(&l, &ia), ["a"]);
        assert_eq!(sessions(&l, &new_b), ["b"]);

        // Re-combine `b` back into `a`, then extract `b` right BEFORE its own
        // multi-pane card `a` -> `[b, a, c, d]`.
        assert!(l.move_session(&session_b, &ia, None));
        assert_eq!(titles(&l, &loose), ["a", "c", "d"]);
        let new_b2 = l
            .take_out_at(
                &session_b,
                Some(loose.clone()),
                CardPlacement::Before(ia.clone()),
            )
            .unwrap();
        assert_eq!(titles(&l, &loose), ["b", "a", "c", "d"]);

        // Dragging already-standalone `b` AFTER `c` repositions it in place
        // (preserving its card id) -> `[a, c, b, d]`.
        let moved = l
            .take_out_at(
                &session_b,
                Some(loose.clone()),
                CardPlacement::After(ic.clone()),
            )
            .unwrap();
        assert_eq!(moved, new_b2);
        assert_eq!(titles(&l, &loose), ["a", "c", "b", "d"]);

        // Dropping already-standalone `b` at the exact gap it already occupies is a no-op.
        assert!(
            l.take_out_at(
                &session_b,
                Some(loose.clone()),
                CardPlacement::Before(id.clone())
            )
            .is_none()
        );
        assert!(
            l.take_out_at(
                &session_b,
                Some(loose.clone()),
                CardPlacement::After(ic.clone())
            )
            .is_none()
        );
        assert!(
            l.take_out_at(
                &session_b,
                Some(loose.clone()),
                CardPlacement::Before(new_b2.clone())
            )
            .is_none()
        );

        // Moving standalone `b` to `Last` puts it at the end -> `[a, c, d, b]`.
        let moved_last = l
            .take_out_at(&session_b, Some(loose.clone()), CardPlacement::Last)
            .unwrap();
        assert_eq!(moved_last, new_b2);
        assert_eq!(titles(&l, &loose), ["a", "c", "d", "b"]);
    }

    #[test]
    fn reconcile_cloud_sessions_preserves_spaces_splits_and_removals() {
        let mut l = Library::default();
        let machine = Machine::cloud("project-a");
        let server_sessions = vec![
            crate::workspace::cloud::agent::Session {
                id: "srv-team".into(),
                agent_id: "agent-1".into(),
                title: Some("Team Channel".into()),
                mode: "cloud_pi".into(),
                visibility: Some("project".into()),
                owner_user_id: None,
                owner_name: None,
                updated_at: "2026-12-03T02:00:00Z".into(),
            },
            crate::workspace::cloud::agent::Session {
                id: "srv-priv".into(),
                agent_id: "agent-1".into(),
                title: Some("Private Review".into()),
                mode: "cloud_pi".into(),
                visibility: Some("private".into()),
                owner_user_id: None,
                owner_name: None,
                updated_at: "2026-12-03T01:00:00Z".into(),
            },
        ];

        assert!(l.reconcile_cloud_sessions("project-a", &server_sessions));
        let loose = Place::loose(machine.clone());
        let rows: Vec<&Card> = l.rows(&loose).collect();
        assert_eq!(rows.len(), 2);
        let team_card_id = rows
            .iter()
            .find(|c| c.sessions[0].thread_id() == Some("srv-team"))
            .unwrap()
            .id
            .clone();
        let priv_card_id = rows
            .iter()
            .find(|c| c.sessions[0].thread_id() == Some("srv-priv"))
            .unwrap()
            .id
            .clone();
        assert!(l.card(&team_card_id).unwrap().sessions[0].shared);
        assert!(!l.card(&priv_card_id).unwrap().sessions[0].shared);

        // User creates a Cloud Space, files Team Channel into it, and merges Private Review as a split pane.
        let space = l.add_space(machine.clone(), "Release Ops".into());
        assert!(l.move_to(
            &team_card_id,
            Place {
                machine: machine.clone(),
                space: Some(space.clone()),
            },
            None,
        ));
        assert!(l.merge(&priv_card_id, &team_card_id, None));
        assert_eq!(l.card(&team_card_id).unwrap().sessions.len(), 2);

        // Reconciling again with an updated server title updates in place WITHOUT breaking the Space or split Card.
        let mut updated = server_sessions.clone();
        updated[0].title = Some("Team Channel v2".into());
        assert!(l.reconcile_cloud_sessions("project-a", &updated));
        assert_eq!(l.cards.len(), 1);
        let card = l.card(&team_card_id).unwrap();
        assert_eq!(card.space.as_deref(), Some(space.as_str()));
        assert_eq!(card.sessions.len(), 2);
        assert_eq!(card.sessions[0].title, "Team Channel v2");

        // Removing the Card suppresses zombie re-insertion on future server polls.
        assert!(l.remove_card(&team_card_id));
        assert!(l.cards.is_empty());
        assert!(!l.reconcile_cloud_sessions("project-a", &updated));
        assert!(l.cards.is_empty());
    }

    #[test]
    fn rehome_card_moves_unsent_draft_to_target_machine_and_space() {
        let mut l = Library::default();
        let draft = Card::of(Machine::Local, None, Session::draft(None));
        let id = draft.id.clone();
        l.insert_first(draft);

        let cloud = Machine::cloud("project-a");
        let cloud_space = l.add_space(cloud.clone(), "Sprint".into());
        assert!(l.rehome_card(&id, cloud.clone(), Some(cloud_space.clone())));
        let moved = l.card(&id).unwrap();
        assert_eq!(moved.machine, cloud);
        assert_eq!(moved.space.as_deref(), Some(cloud_space.as_str()));
        assert_eq!(l.rows(&Place::loose(Machine::Local)).count(), 0);
        assert_eq!(
            l.rows(&Place {
                machine: cloud,
                space: Some(cloud_space),
            })
            .count(),
            1
        );
    }

    #[test]
    fn cloud_reconcile_tracks_owners_and_prunes_locked_teammate_tasks() {
        let mut l = Library::default();
        let sessions = vec![
            crate::workspace::cloud::agent::Session {
                id: "alice-task".into(),
                agent_id: "agent-1".into(),
                title: Some("Alice's report".into()),
                mode: "cloud_pi".into(),
                visibility: Some("project".into()),
                owner_user_id: Some("user-alice".into()),
                owner_name: Some("Alice".into()),
                updated_at: "2026-12-04T02:00:00Z".into(),
            },
            crate::workspace::cloud::agent::Session {
                id: "bob-task".into(),
                agent_id: "agent-1".into(),
                title: Some("Bob's draft".into()),
                mode: "cloud_pi".into(),
                visibility: Some("private".into()),
                owner_user_id: Some("user-bob".into()),
                owner_name: Some("Bob".into()),
                updated_at: "2026-12-04T01:00:00Z".into(),
            },
        ];
        assert!(l.reconcile_cloud_sessions("project-team", &sessions));
        let alice = l
            .cards
            .iter()
            .flat_map(|c| &c.sessions)
            .find(|s| s.thread_id() == Some("alice-task"))
            .unwrap();
        assert_eq!(alice.owner_user_id.as_deref(), Some("user-alice"));
        assert_eq!(alice.owner_name.as_deref(), Some("Alice"));
        assert!(alice.shared);

        // Bob toggles his own task visibility to shared.
        assert!(l.set_cloud_session_shared("project-team", "bob-task", true));
        assert!(
            l.cards
                .iter()
                .flat_map(|c| &c.sessions)
                .find(|s| s.thread_id() == Some("bob-task"))
                .unwrap()
                .shared
        );

        // Alice locks her task -> server omits `alice-task` from Bob's list.
        let present: HashSet<&str> = ["bob-task"].into_iter().collect();
        let pruned = l.prune_absent_teammate_cloud_sessions("project-team", "user-bob", &present);
        assert_eq!(pruned.len(), 1);
        assert_eq!(l.cards.len(), 1);
        assert_eq!(l.cards[0].sessions[0].thread_id(), Some("bob-task"));
    }

    #[test]
    fn reconcile_cloud_byo_sessions_preserves_codex_runtime_survives_persistence_and_respects_dismissal()
     {
        use crate::agent::connections::legacy_runtime_registry::Runtime;
        use crate::features::cloud::ByoSessionSummary;
        use crate::workspace::cloud::personal_agent::CliAgentId;

        let mut l = Library::default();
        let byo = vec![ByoSessionSummary {
            session_id: "byo-session-abc".into(),
            project_id: "proj-bondi".into(),
            cli: CliAgentId::Codex,
            runtime_id: "cloud-byo-codex".into(),
            title: "你能操纵电脑吗?".into(),
            created_at: "2026-12-07T01:00:00Z".into(),
            updated_at: "2026-12-07T01:00:05Z".into(),
            updated_at_ms: 1_765_000_005_000,
            provider_session_id: Some("codex-thread-1".into()),
            terminal_state: "completed".into(),
        }];
        assert!(l.reconcile_cloud_byo_sessions("proj-bondi", &byo));
        assert_eq!(l.cards.len(), 1);
        let session = &l.cards[0].sessions[0];
        assert!(!session.is_draft());
        assert_eq!(session.updated_at_ms, Some(1_765_000_005_000));
        assert_eq!(
            session.saved,
            Some(RetainedItem::Chat {
                runtime: Runtime::from_static("codex").to_provider_id(),
                thread: Some("byo-session-abc".into()),
                title: "你能操纵电脑吗?".into(),
                runtime_id: Some("cloud-byo-codex".into()),
            })
        );

        // Hosted server reconciliation never overwrites or removes the BYO card.
        let hosted = vec![crate::workspace::cloud::agent::Session {
            id: "hosted-1".into(),
            agent_id: "agent-1".into(),
            title: Some("Hosted task".into()),
            mode: "cloud_pi".into(),
            visibility: Some("private".into()),
            owner_user_id: Some("user-me".into()),
            owner_name: None,
            updated_at: "2026-12-07T01:01:00Z".into(),
        }];
        assert!(l.reconcile_cloud_sessions("proj-bondi", &hosted));
        let present: HashSet<&str> = ["hosted-1"].into_iter().collect();
        assert!(
            l.prune_absent_teammate_cloud_sessions("proj-bondi", "user-me", &present)
                .is_empty()
        );
        assert_eq!(l.cards.len(), 2);

        // Persisting and reloading workbench library retains the Codex BYO card intact.
        let saved_json = super::super::persistence::to_saved(&l).expect("serializes");
        let reloaded = super::super::persistence::read_library(saved_json).expect("deserializes");
        let reloaded_byo = reloaded
            .cards
            .iter()
            .flat_map(|c| &c.sessions)
            .find(|s| s.thread_id() == Some("byo-session-abc"))
            .expect("BYO card survives library persistence");
        assert_eq!(
            reloaded_byo.saved,
            Some(RetainedItem::Chat {
                runtime: Runtime::from_static("codex").to_provider_id(),
                thread: Some("byo-session-abc".into()),
                title: "你能操纵电脑吗?".into(),
                runtime_id: Some("cloud-byo-codex".into()),
            })
        );

        // Deleting the card records a tombstone so future reconciliation never resurrects it.
        let card_id = l
            .cards
            .iter()
            .find(|c| c.sessions[0].thread_id() == Some("byo-session-abc"))
            .unwrap()
            .id
            .clone();
        assert!(l.remove_card(&card_id));
        assert!(!l.reconcile_cloud_byo_sessions("proj-bondi", &byo));
        assert!(
            l.cards
                .iter()
                .all(|c| c.sessions[0].thread_id() != Some("byo-session-abc"))
        );
    }

    #[test]
    fn deduplicate_threads_and_ownership_guard_enforce_one_card_per_local_thread() {
        let mut l = Library::default();
        let mut s1 = Session::draft(None);
        s1.title = "再换一个稍微大点的题".into();
        s1.saved = Some(RetainedItem::Chat {
            runtime: Runtime::from_static("claude").to_provider_id(),
            thread: Some("48738ca3".into()),
            title: "再换一个稍微大点的题".into(),
            runtime_id: Some("claude".into()),
        });
        let mut s2 = Session::draft(None);
        s2.title = "再换一个稍微大点的题".into();
        s2.saved = Some(RetainedItem::Chat {
            runtime: Runtime::from_static("claude").to_provider_id(),
            thread: Some("48738ca3".into()),
            title: "再换一个稍微大点的题".into(),
            runtime_id: Some("claude".into()),
        });
        let mut s3 = Session::draft(None);
        s3.title = "质因数分解".into();
        s3.saved = Some(RetainedItem::Chat {
            runtime: Runtime::from_static("codex").to_provider_id(),
            thread: Some("dfe2f495".into()),
            title: "质因数分解".into(),
            runtime_id: Some("codex".into()),
        });
        let id1 = s1.id.clone();
        let id2 = s2.id.clone();
        l.cards.push(Card::of(Machine::Local, None, s1));
        l.cards.push(Card::of(Machine::Local, None, s2));
        l.cards.push(Card::of(Machine::Local, None, s3));

        assert!(l.thread_owned_by_other(&id2, &Machine::Local, "48738ca3"));
        assert!(!l.thread_owned_by_other(&id1, &Machine::Local, "nonexistent"));
        assert!(l.deduplicate_threads());
        assert_eq!(l.cards.len(), 2);
        assert_eq!(l.cards[0].sessions[0].id, id1);
        assert_eq!(l.cards[1].sessions[0].thread_id(), Some("dfe2f495"));
        assert!(!l.deduplicate_threads());
    }

    #[test]
    fn cloud_identities_are_order_independent_and_converge_on_cloud_appearance() {
        use crate::ui::components::{COMPUTER_COLORS, ComputerBanner, ComputerShape};
        use crate::workspace::cloud::services::{ProjectAppearance, ProjectAppearanceBanner};

        let mut lib = Library::default();
        let order_ab = lib.resolve_computer_identities(&["proj-alpha", "proj-beta"]);
        let order_ba = lib.resolve_computer_identities(&["proj-beta", "proj-alpha"]);
        assert_eq!(order_ab["proj-alpha"], order_ba["proj-alpha"]);
        assert_eq!(order_ab["proj-beta"], order_ba["proj-beta"]);

        let entries = vec![CloudEntry {
            id: "proj-alpha".into(),
            name: "Trash Can".into(),
            appearance: Some(ProjectAppearance {
                version: 1,
                shape: Some("macpro13".into()),
                color: Some(format!("#{:06X}", COMPUTER_COLORS[5])),
                banner: Some(ProjectAppearanceBanner {
                    kind: "neutral".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }];
        assert!(lib.sync_cloud_appearances(&entries));
        // Second sync with identical cloud data is a no-op.
        assert!(!lib.sync_cloud_appearances(&entries));

        let resolved = lib.resolve_computer_identities(&["proj-alpha"]);
        let alpha = &resolved["proj-alpha"];
        assert_eq!(alpha.shape, ComputerShape::MacPro13);
        assert_eq!(alpha.color, COMPUTER_COLORS[5]);
        assert_eq!(alpha.banner, Some(ComputerBanner::Neutral));
    }

    fn cloud_entry(id: &str, manage: bool, color: Option<u32>) -> CloudEntry {
        use crate::workspace::cloud::services::ProjectAppearance;
        CloudEntry {
            id: id.into(),
            name: id.into(),
            can_rename: manage,
            appearance: color.map(|c| ProjectAppearance {
                version: 1,
                shape: Some("macpro13".into()),
                color: Some(format!("#{c:06X}")),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn identity_colored(id: &str, color: u32) -> ComputerIdentity {
        ComputerIdentity {
            color,
            ..ComputerIdentity::cloud_deterministic(id)
        }
    }

    #[test]
    fn a_look_chosen_here_is_kept_until_the_cloud_has_it() {
        use crate::ui::components::COMPUTER_COLORS;
        let (rose, sage) = (COMPUTER_COLORS[5], COMPUTER_COLORS[3]);
        let mut lib = Library::default();
        lib.set_computer_identity("proj-a".into(), identity_colored("proj-a", rose));
        assert!(lib.mark_appearance_unsynced("proj-a"));
        assert!(
            !lib.mark_appearance_unsynced("local"),
            "This Mac has no cloud copy"
        );

        // The cloud still has the older look: the one chosen here stays.
        let older = [cloud_entry("proj-a", true, Some(sage))];
        lib.sync_cloud_appearances(&older);
        assert_eq!(lib.computer_identities["proj-a"].color, rose);
        assert_eq!(lib.unsynced_appearances().collect::<Vec<_>>(), ["proj-a"]);

        // Kept across launches.
        let saved = super::super::persistence::to_saved(&lib).unwrap();
        let reread = super::super::persistence::read_library(saved).unwrap();
        assert_eq!(
            reread.unsynced_appearances().collect::<Vec<_>>(),
            ["proj-a"]
        );

        // Once saved, the cloud is the source of truth again.
        assert!(lib.mark_appearance_synced("proj-a"));
        lib.sync_cloud_appearances(&older);
        assert_eq!(lib.computer_identities["proj-a"].color, sage);
    }

    #[test]
    fn a_look_only_on_this_computer_is_queued_for_the_cloud() {
        use crate::ui::components::COMPUTER_COLORS;
        let mut lib = Library::default();
        lib.set_computer_identity("mine".into(), identity_colored("mine", COMPUTER_COLORS[5]));
        lib.set_computer_identity("team".into(), identity_colored("team", COMPUTER_COLORS[2]));
        lib.set_computer_identity(
            "saved".into(),
            identity_colored("saved", COMPUTER_COLORS[4]),
        );
        let entries = [
            cloud_entry("mine", true, None),
            // A teammate's machine this account may not manage stays local.
            cloud_entry("team", false, None),
            cloud_entry("saved", true, Some(COMPUTER_COLORS[4])),
            // Nothing chosen here: nothing to save.
            cloud_entry("fresh", true, None),
        ];
        assert!(lib.sync_cloud_appearances(&entries));
        assert_eq!(lib.unsynced_appearances().collect::<Vec<_>>(), ["mine"]);

        // Forgetting the machine forgets its queued look.
        lib.remove_cloud_machine("mine");
        assert_eq!(lib.unsynced_appearances().count(), 0);
    }

    #[test]
    fn uncustomised_cloud_machines_never_share_a_color() {
        use crate::ui::components::COMPUTER_COLORS;
        let ids: Vec<String> = (0..7).map(|n| format!("01a2-proj-{n}")).collect();
        let entries: Vec<CloudEntry> = ids.iter().map(|id| cloud_entry(id, true, None)).collect();
        let hashed: HashSet<u32> = ids
            .iter()
            .map(|id| ComputerIdentity::cloud_deterministic(id).color)
            .collect();
        assert!(hashed.len() < ids.len(), "the hash alone repeats colors");

        let mut lib = Library::default();
        lib.sync_cloud_appearances(&entries);
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let resolved = lib.resolve_computer_identities(&id_refs);
        let colors: HashSet<u32> = ids.iter().map(|id| resolved[id].color).collect();
        assert_eq!(colors.len(), ids.len(), "seven machines, seven colors");
        let shapes: HashSet<_> = ids.iter().map(|id| resolved[id].shape).collect();
        assert_eq!(shapes.len(), ids.len());
        // The oldest machine keeps its hashed look; nothing here is saved.
        assert_eq!(
            resolved[&ids[0]],
            ComputerIdentity::cloud_deterministic(&ids[0])
        );
        assert!(lib.computer_identities.is_empty());
        assert_eq!(lib.unsynced_appearances().count(), 0);

        // A look someone chose is never handed out as a default.
        let mut lib = Library::default();
        let taken = ComputerIdentity::cloud_deterministic(&ids[1]).color;
        lib.set_computer_identity(ids[0].clone(), identity_colored(&ids[0], taken));
        lib.sync_cloud_appearances(&entries[..2]);
        let resolved = lib.resolve_computer_identities(&id_refs[..2]);
        assert_eq!(resolved[&ids[0]].color, taken);
        assert_ne!(resolved[&ids[1]].color, taken);

        // A newer machine never repaints the older ones.
        let mut lib = Library::default();
        lib.sync_cloud_appearances(&entries[..3]);
        let before = lib.resolve_computer_identities(&id_refs[..3]);
        lib.sync_cloud_appearances(&entries);
        let after = lib.resolve_computer_identities(&id_refs[..3]);
        assert_eq!(before, after);
        assert!(COMPUTER_COLORS[1..].contains(&after[&ids[2]].color));
    }
}
