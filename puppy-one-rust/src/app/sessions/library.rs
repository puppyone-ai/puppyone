//! How the user arranged their sessions, as the session store saves it:
//! each machine's Spaces and loose cards, in the order the user left them,
//! and what was archived. A card is a workspace: the chats (and terminals)
//! it shows side by side, left to right. A chat's folder is one of its own
//! facts; it never decides where the chat sits.
use super::arrangement::Arrangement;
use crate::features::agent_bench::{Edge, MAX_PANES, RetainedItem};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The saved state's key in the UI state store.
pub(super) const STORE_KEY: &str = "__puppytwo_sidebar_library__";
pub(super) const VERSION: u8 = 2;
/// Archived entries kept; the oldest leave first.
const ARCHIVE_LIMIT: usize = 200;
/// Chats one card shows side by side: as many as its panes.
pub const CARD_CHATS: usize = MAX_PANES;

/// The computer a chat runs on. Only this one for now; Cloud computers and
/// other hosts join as their own machines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Machine {
    #[default]
    Local,
}

/// A group of cards the user made and named.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Space {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub machine: Machine,
}

/// One chat (or terminal) of a card, or a new one not yet sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    /// The folder it works in; `None` runs it in the home folder.
    #[serde(default)]
    pub folder: Option<PathBuf>,
    #[serde(default)]
    pub title: String,
    /// What it reopens as, once it has run. A new chat has none and is
    /// never saved.
    #[serde(default)]
    pub saved: Option<RetainedItem>,
}
impl Chat {
    pub fn draft(folder: Option<PathBuf>) -> Self {
        Self {
            id: new_id(),
            folder,
            title: String::new(),
            saved: None,
        }
    }
    pub fn is_draft(&self) -> bool {
        self.saved.is_none()
    }
    /// A terminal: a process, closed rather than archived.
    pub fn is_terminal(&self) -> bool {
        matches!(self.saved, Some(RetainedItem::Terminal { .. }))
    }
    /// What an archive keeps of a chat: a conversation that ran.
    fn archivable(&self) -> bool {
        matches!(self.saved, Some(RetainedItem::Chat { .. }))
    }
}

/// One row: a workspace showing its chats split as the user arranged them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    #[serde(default)]
    pub machine: Machine,
    #[serde(default)]
    pub space: Option<String>,
    /// The name the user gave it; otherwise it goes by its first chat's.
    #[serde(default)]
    pub name: Option<String>,
    /// In reading order (left to right, top to bottom) as `layout` places
    /// them. Changed only through the card, which keeps both in step.
    #[serde(default)]
    pub chats: Vec<Chat>,
    /// How the chats share the card; a card saved before cards kept one
    /// reads as equal columns.
    #[serde(default)]
    layout: Option<Arrangement>,
}
impl Card {
    pub fn of(machine: Machine, space: Option<String>, chat: Chat) -> Self {
        Self {
            id: new_id(),
            machine,
            space,
            name: None,
            layout: Some(Arrangement::pane(&chat.id)),
            chats: vec![chat],
        }
    }
    /// How the chats share the card.
    pub fn layout(&self) -> Arrangement {
        self.layout
            .clone()
            .filter(|l| self.matches(l))
            .or_else(|| Arrangement::columns(self.chats.iter().map(|c| c.id.as_str())))
            .unwrap_or_else(|| Arrangement::pane(""))
    }
    pub fn layout_mut(&mut self) -> Option<&mut Arrangement> {
        self.mend();
        self.layout.as_mut()
    }
    /// Whether `layout` places exactly this card's chats.
    fn matches(&self, layout: &Arrangement) -> bool {
        let mut placed = layout.sessions();
        placed.sort_unstable();
        let mut chats: Vec<&str> = self.chats.iter().map(|c| c.id.as_str()).collect();
        chats.sort_unstable();
        placed == chats
    }
    /// A layout that is missing or places other chats than the card's
    /// becomes equal columns; the chats follow the layout's order.
    fn mend(&mut self) {
        if !self.layout.as_ref().is_some_and(|l| self.matches(l)) {
            self.layout = Arrangement::columns(self.chats.iter().map(|c| c.id.as_str()));
        }
        if let Some(layout) = &self.layout {
            let order = layout.sessions();
            self.chats
                .sort_by_key(|c| order.iter().position(|s| *s == c.id).unwrap_or(usize::MAX));
        }
    }
    /// Chat `chat` joins the card on `at`'s edge of a chat (halving its
    /// room), or as a last column.
    pub fn put(&mut self, chat: Chat, at: Option<(&str, Edge)>) {
        self.mend();
        let pane = Arrangement::pane(&chat.id);
        self.layout = Some(match (self.layout.take(), at) {
            (Some(layout), Some((target, edge))) if layout.contains(target) => {
                layout.insert_at(target, edge, pane)
            }
            (Some(layout), _) => layout.append(pane),
            (None, _) => pane,
        });
        self.chats.push(chat);
        self.mend();
    }
    /// Card `other`'s chats join this one, split as they were, on `at`'s
    /// edge of a chat or as a last column.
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
        self.chats.extend(other.chats);
        self.mend();
    }
    /// Chat `id` leaves the card; its room goes to its neighbours.
    pub fn take(&mut self, id: &str) -> Option<Chat> {
        let at = self.chats.iter().position(|c| c.id == id)?;
        let chat = self.chats.remove(at);
        self.layout = self.layout.take().and_then(|l| l.without(id));
        self.mend();
        Some(chat)
    }
    /// Only the chats `keep` keeps stay.
    pub(super) fn retain(&mut self, keep: impl Fn(&Chat) -> bool) {
        let gone: Vec<String> = self
            .chats
            .iter()
            .filter(|c| !keep(c))
            .map(|c| c.id.clone())
            .collect();
        for id in gone {
            self.take(&id);
        }
    }
    /// Its name, or its first named chat's; `None` for new chats only.
    pub fn title(&self) -> Option<&str> {
        self.name.as_deref().or_else(|| {
            self.chats
                .iter()
                .map(|c| c.title.trim())
                .find(|t| !t.is_empty())
        })
    }
    pub fn is_draft(&self) -> bool {
        self.chats.iter().all(Chat::is_draft)
    }
    pub fn place(&self) -> Place {
        Place {
            machine: self.machine,
            space: self.space.clone(),
        }
    }
}

/// What was archived, to bring back from the Archived list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Archived {
    Card {
        card: Card,
    },
    Space {
        space: Space,
        cards: Vec<Card>,
        /// Its position among the machine's Spaces.
        index: usize,
    },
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
    /// Newest first.
    #[serde(default)]
    pub archived: Vec<Archived>,
}
impl Library {
    /// Cards whose Space is gone fall back to their machine's loose cards.
    pub(super) fn normalized(mut self) -> Self {
        let spaces: Vec<String> = self.spaces.iter().map(|s| s.id.clone()).collect();
        for card in &mut self.cards {
            if card.space.as_ref().is_some_and(|s| !spaces.contains(s)) {
                card.space = None;
            }
            card.mend();
        }
        self.cards.retain(|c| !c.chats.is_empty());
        self
    }

    pub fn card(&self, id: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.id == id)
    }
    pub fn card_mut(&mut self, id: &str) -> Option<&mut Card> {
        self.cards.iter_mut().find(|c| c.id == id)
    }
    /// The card showing chat `id`.
    pub fn card_of(&self, chat: &str) -> Option<&Card> {
        self.cards
            .iter()
            .find(|c| c.chats.iter().any(|x| x.id == chat))
    }
    pub fn chat(&self, id: &str) -> Option<&Chat> {
        self.cards
            .iter()
            .flat_map(|c| &c.chats)
            .find(|c| c.id == id)
    }
    pub fn chat_mut(&mut self, id: &str) -> Option<&mut Chat> {
        self.cards
            .iter_mut()
            .flat_map(|c| &mut c.chats)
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
    pub fn spaces_of(&self, machine: Machine) -> impl Iterator<Item = &Space> + '_ {
        self.spaces.iter().filter(move |s| s.machine == machine)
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
    pub fn remove(&mut self, id: &str) -> Option<Card> {
        let at = self.cards.iter().position(|c| c.id == id)?;
        Some(self.cards.remove(at))
    }
    /// Moves card `id` into `place` (on its own machine), before the card
    /// `before`, or first when `before` is `None`.
    pub fn move_to(&mut self, id: &str, place: Place, before: Option<&str>) -> bool {
        if before == Some(id) {
            return false;
        }
        let Some(card) = self.card(id) else {
            return false;
        };
        if card.machine != place.machine
            || place.space.as_ref().is_some_and(|s| {
                self.space(s)
                    .is_none_or(|space| space.machine != place.machine)
            })
        {
            return false;
        }
        let Some(mut card) = self.remove(id) else {
            return false;
        };
        card.space = place.space.clone();
        match before.and_then(|b| self.cards.iter().position(|c| c.id == b)) {
            Some(at) if self.cards[at].place() == place => self.cards.insert(at, card),
            _ => self.insert_first(card),
        }
        true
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

    /// Chat `chat` joins card `card` on `at`'s edge of one of its chats
    /// (a last column when `None`); a card it leaves empty goes. A full
    /// card takes nothing from another.
    pub fn move_chat(&mut self, chat: &str, card: &str, at: Option<(&str, Edge)>) -> bool {
        if at.is_some_and(|(target, _)| target == chat) {
            return false;
        }
        let Some(source) = self.card_of(chat).map(|c| c.id.clone()) else {
            return false;
        };
        let Some(target) = self.card(card) else {
            return false;
        };
        if source != card && target.chats.len() >= CARD_CHATS {
            return false;
        }
        let Some(moved) = self.take_chat(chat, source != card) else {
            return false;
        };
        let target = self.card_mut(card).expect("the target card is kept");
        target.put(moved, at);
        true
    }
    /// A new chat in card `card`, on `at`'s edge of one of its chats (a
    /// last column when `None`).
    pub fn add_chat(&mut self, card: &str, chat: Chat, at: Option<(&str, Edge)>) -> bool {
        let Some(target) = self.card_mut(card) else {
            return false;
        };
        if target.chats.len() >= CARD_CHATS {
            return false;
        }
        target.put(chat, at);
        true
    }
    /// Chat `id` leaves its card; the card goes with its last chat.
    pub fn remove_chat(&mut self, id: &str) -> Option<Chat> {
        self.take_chat(id, true)
    }
    fn take_chat(&mut self, id: &str, drop_empty: bool) -> Option<Chat> {
        let at = self
            .cards
            .iter()
            .position(|c| c.chats.iter().any(|x| x.id == id))?;
        let card = &mut self.cards[at];
        let chat = card.take(id)?;
        if drop_empty && card.chats.is_empty() {
            self.cards.remove(at);
        }
        Some(chat)
    }
    /// Chat `id` leaves a card it shares for a card of its own in `place`
    /// (right after the card it left when that is in `place`, else first).
    /// Returns the new card.
    pub fn take_out(&mut self, id: &str, place: Option<Place>) -> Option<String> {
        let source = self.card_of(id)?;
        let (source_id, home) = (source.id.clone(), source.place());
        if source.chats.len() < 2 && place.as_ref().is_none_or(|p| *p == home) {
            return None;
        }
        let place = place.unwrap_or(home.clone());
        if place
            .space
            .as_ref()
            .is_some_and(|s| self.space(s).is_none())
        {
            return None;
        }
        let chat = self.remove_chat(id)?;
        let card = Card::of(place.machine, place.space.clone(), chat);
        let new = card.id.clone();
        match self.cards.iter().position(|c| c.id == source_id) {
            Some(at) if place == home => self.cards.insert(at + 1, card),
            _ => self.insert_first(card),
        }
        Some(new)
    }
    /// Card `source`'s chats join card `target`, split as they were, on
    /// `at`'s edge of one of its chats (a last column when `None`), and
    /// `source` goes. A card that would overflow takes nothing.
    pub fn merge(&mut self, source: &str, target: &str, at: Option<(&str, Edge)>) -> bool {
        if source == target {
            return false;
        }
        let (Some(from), Some(into)) = (self.card(source), self.card(target)) else {
            return false;
        };
        if from.machine != into.machine || from.chats.len() + into.chats.len() > CARD_CHATS {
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
            },
        );
        id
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

    /// Card `id` leaves its place for the Archived list with its
    /// conversations; new chats and terminals are not kept (a card of those
    /// only is just dropped).
    pub fn archive_card(&mut self, id: &str) -> bool {
        let Some(mut card) = self.remove(id) else {
            return false;
        };
        card.retain(Chat::archivable);
        if !card.chats.is_empty() {
            self.push_archived(Archived::Card { card });
        }
        true
    }
    /// The Space and its cards leave together.
    pub fn archive_space(&mut self, id: &str) -> bool {
        let Some(at) = self.spaces.iter().position(|s| s.id == id) else {
            return false;
        };
        let space = self.spaces.remove(at);
        let index = self.spaces[..at]
            .iter()
            .filter(|s| s.machine == space.machine)
            .count();
        let (cards, kept): (Vec<Card>, Vec<Card>) = std::mem::take(&mut self.cards)
            .into_iter()
            .partition(|c| c.space.as_deref() == Some(id));
        self.cards = kept;
        let cards = cards
            .into_iter()
            .filter_map(|mut c| {
                c.retain(Chat::archivable);
                (!c.chats.is_empty()).then_some(c)
            })
            .collect();
        self.push_archived(Archived::Space {
            space,
            cards,
            index,
        });
        true
    }
    fn push_archived(&mut self, archived: Archived) {
        self.archived.insert(0, archived);
        self.archived.truncate(ARCHIVE_LIMIT);
    }
    /// Brings back Archived entry `index`; returns the cards that came
    /// back. A card whose Space is gone comes back loose.
    pub fn restore(&mut self, index: usize) -> Vec<String> {
        if index >= self.archived.len() {
            return Vec::new();
        }
        match self.archived.remove(index) {
            Archived::Card { mut card } => {
                if card.space.as_ref().is_some_and(|s| self.space(s).is_none()) {
                    card.space = None;
                }
                let id = card.id.clone();
                self.insert_first(card);
                vec![id]
            }
            Archived::Space {
                space,
                cards,
                index,
            } => {
                let machine = space.machine;
                let at = self
                    .spaces
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.machine == machine)
                    .nth(index)
                    .map(|(at, _)| at)
                    .unwrap_or_else(|| {
                        self.spaces
                            .iter()
                            .rposition(|s| s.machine == machine)
                            .map_or(self.spaces.len(), |last| last + 1)
                    });
                self.spaces.insert(at, space);
                let ids = cards.iter().map(|c| c.id.clone()).collect();
                self.cards.extend(cards);
                ids
            }
        }
    }
}

/// Version 1: one chat per row ("element").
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
                super::Chat {
                    id: new_id(),
                    folder: self.folder,
                    title: self.title,
                    saved: self.chat,
                },
            );
            card.id = self.id;
            card
        }
    }
    #[derive(Deserialize)]
    #[serde(tag = "kind", rename_all = "kebab-case")]
    enum Archived {
        Element {
            element: Element,
        },
        Space {
            space: super::Space,
            elements: Vec<Element>,
            index: usize,
        },
    }
    #[derive(Deserialize)]
    pub(in crate::app::sessions) struct Library {
        #[serde(default)]
        spaces: Vec<super::Space>,
        #[serde(default)]
        elements: Vec<Element>,
        #[serde(default)]
        archived: Vec<Archived>,
    }
    impl Library {
        pub(in crate::app::sessions) fn into_cards(self) -> super::Library {
            super::Library {
                version: VERSION,
                spaces: self.spaces,
                cards: self.elements.into_iter().map(Element::into_card).collect(),
                archived: self
                    .archived
                    .into_iter()
                    .map(|a| match a {
                        Archived::Element { element } => super::Archived::Card {
                            card: element.into_card(),
                        },
                        Archived::Space {
                            space,
                            elements,
                            index,
                        } => super::Archived::Space {
                            space,
                            cards: elements.into_iter().map(Element::into_card).collect(),
                            index,
                        },
                    })
                    .collect(),
            }
        }
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::connections::legacy_runtime_registry::Runtime;
    use crate::app::sessions::arrangement::Arrangement;

    fn chat(title: &str) -> Chat {
        let mut c = Chat::draft(None);
        c.title = title.into();
        c.saved = Some(RetainedItem::Chat {
            runtime: Runtime::Codex,
            thread: Some(format!("thread-{title}")),
            title: title.into(),
            runtime_id: Some("codex".into()),
        });
        c
    }
    fn card(title: &str) -> Card {
        Card::of(Machine::Local, None, chat(title))
    }
    fn titles(library: &Library, place: &Place) -> Vec<String> {
        library
            .rows(place)
            .map(|c| c.title().unwrap_or_default().to_owned())
            .collect()
    }
    fn chats(library: &Library, card: &str) -> Vec<String> {
        library
            .card(card)
            .unwrap()
            .chats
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
    fn chats_team_up_rearrange_and_come_out() {
        let mut l = Library::default();
        let (a, b, c) = (card("a"), card("b"), card("c"));
        let (ia, ib, ic) = (a.id.clone(), b.id.clone(), c.id.clone());
        let chat_b = b.chats[0].id.clone();
        l.insert_first(c);
        l.insert_first(b);
        l.insert_first(a);
        // Card b's chat joins card a, and card b goes.
        assert!(l.merge(&ib, &ia, None));
        assert!(l.card(&ib).is_none());
        assert_eq!(chats(&l, &ia), ["a", "b"]);
        // Card c's chat moves in on b's left; c, left empty, goes.
        let chat_c = l.card(&ic).unwrap().chats[0].id.clone();
        assert!(l.move_chat(&chat_c, &ia, Some((&chat_b, Edge::Left))));
        assert!(l.card(&ic).is_none());
        assert_eq!(chats(&l, &ia), ["a", "c", "b"]);
        // Rearranged within the card: b under c, then c last again.
        assert!(l.move_chat(&chat_b, &ia, Some((&chat_c, Edge::Bottom))));
        assert_eq!(chats(&l, &ia), ["a", "c", "b"]);
        assert!(matches!(
            l.card(&ia).unwrap().layout(),
            Arrangement::Split { ref parts, .. } if parts.len() == 2
        ));
        assert!(l.move_chat(&chat_b, &ia, Some((&chat_c, Edge::Left))));
        assert_eq!(chats(&l, &ia), ["a", "b", "c"]);
        // Nothing lands on itself.
        assert!(!l.move_chat(&chat_b, &ia, Some((&chat_b, Edge::Top))));
        // Taken out: a card of its own right after the one it left.
        let out = l.take_out(&chat_b, None).unwrap();
        assert_eq!(chats(&l, &ia), ["a", "c"]);
        let loose = Place::loose(Machine::Local);
        assert_eq!(titles(&l, &loose), ["a", "b"]);
        assert_eq!(chats(&l, &out), ["b"]);
        // A chat alone in its card has nothing to come out of.
        assert!(l.take_out(&chat_b, None).is_none());
        // A full card takes no more.
        for n in 0..4 {
            assert!(l.add_chat(&ia, chat(&format!("n{n}")), None));
        }
        assert!(!l.add_chat(&ia, chat("too many"), None));
        assert!(!l.merge(&out, &ia, None));
    }

    #[test]
    fn a_card_archives_its_conversations_not_its_terminals() {
        let mut l = Library::default();
        let a = card("a");
        let ia = a.id.clone();
        l.insert_first(a);
        let mut shell = Chat::draft(None);
        shell.saved = Some(RetainedItem::Terminal {
            title: "zsh".into(),
            runtime: None,
        });
        assert!(shell.is_terminal());
        assert!(l.add_chat(&ia, shell, None));
        assert!(l.archive_card(&ia));
        let Archived::Card { card } = &l.archived[0] else {
            panic!("the card is archived");
        };
        assert_eq!(card.chats.len(), 1, "the terminal is closed, not kept");
        let mut lone = Chat::draft(None);
        lone.saved = Some(RetainedItem::Terminal {
            title: "zsh".into(),
            runtime: None,
        });
        let lone = Card::of(Machine::Local, None, lone);
        let il = lone.id.clone();
        l.insert_first(lone);
        assert!(l.archive_card(&il));
        assert_eq!(l.archived.len(), 1, "a card of a terminal only is dropped");
    }

    #[test]
    fn archiving_and_restoring_keeps_places() {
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
            Chat::draft(None),
        ));

        assert!(l.archive_card(&ia));
        assert!(l.card(&ia).is_none());
        assert!(l.archive_space(&other));
        assert_eq!(l.spaces.len(), 1);
        assert!(l.cards.is_empty(), "the Space's cards leave with it");
        let Archived::Space { cards, .. } = &l.archived[0] else {
            panic!("the Space is the newest archived entry");
        };
        assert_eq!(cards.len(), 1, "a card of new chats is not archived");

        assert_eq!(l.restore(0).len(), 1);
        let names: Vec<&str> = l.spaces.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["home", "work"]);
        assert_eq!(l.restore(0), vec![ia.clone()]);
        assert_eq!(l.card(&ia).unwrap().space.as_deref(), Some(space.as_str()));
        assert!(l.archive_card(&ia));
        assert!(l.archive_space(&space));
        assert_eq!(l.restore(1), vec![ia.clone()]);
        assert_eq!(l.card(&ia).unwrap().space, None);
    }
}
