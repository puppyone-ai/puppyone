//! A projection of the local library, not a second collection of sessions.
//! Only the selected-computer, grouped layout opts into the recent list.
use super::layout::{BOTTOM_PAD, CardRowStyle, LayoutBuilder, SidebarLayout, SidebarRowKind};
use super::path_groups::PathHeading;
use super::*;
use std::path::PathBuf;

const PROJECT_LIMIT: usize = 2;
const PREVIEW_LIMIT: usize = 3;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Group {
    Chats,
    Folder(PathBuf),
    Space(String),
}

pub(super) struct Section {
    pub key: Group,
    pub name: String,
    parent: Option<String>,
    pub cards: Vec<String>,
    chat_count: usize,
    heading_id: String,
    folded: bool,
    hidden_mark: Option<Mark>,
}

struct Bucket<'a> {
    key: Group,
    name: String,
    cards: Vec<&'a Card>,
    folded: bool,
}

impl<'a> Bucket<'a> {
    fn new(key: Group, name: String, folded: bool) -> Self {
        Self {
            key,
            name,
            cards: Vec::new(),
            folded,
        }
    }
    fn chat_count(&self, home: &std::path::Path) -> usize {
        self.cards
            .iter()
            .flat_map(|c| &c.sessions)
            .filter(|s| {
                let folder = s
                    .folder
                    .as_deref()
                    .filter(|p| p.is_absolute() && *p != home);
                match &self.key {
                    Group::Chats => folder.is_none(),
                    Group::Folder(root) => folder == Some(root.as_path()),
                    Group::Space(_) => true,
                }
            })
            .filter_map(|pane| pane.thread_id().filter(|id| !id.trim().is_empty()))
            .collect::<HashSet<_>>()
            .len()
    }

    fn rank(&self) -> Option<u64> {
        self.cards
            .iter()
            .flat_map(|c| &c.sessions)
            .filter_map(|s| s.sent_order)
            .max()
    }
}

/// Reserve one row per open group before allocating a second or third row.
/// A very short window gets one scrolling list, never nested scroll regions.
fn previews(sizes: &[usize], mut budget: usize) -> Vec<usize> {
    let mut slots = vec![0; sizes.len()];
    budget = budget.max(sizes.iter().filter(|&&n| n != 0).count());
    for round in 0..PREVIEW_LIMIT {
        for (size, slots) in sizes.iter().zip(&mut slots) {
            if *size > round && budget != 0 {
                *slots += 1;
                budget -= 1;
            }
        }
    }
    slots
}

impl AgentSidebar {
    pub(in crate::app) fn reveal_submission(&mut self, session: &str, cx: &mut Context<Self>) {
        let sessions = self.sessions.read(cx);
        if !self.view.groups_by_path() || self.overview || !sessions.active_machine().is_local() {
            return;
        }
        let Some(card) = sessions.library().card_of(session) else {
            return;
        };
        if card.space.is_none() {
            let group = sessions
                .library()
                .session(session)
                .and_then(|s| s.folder.clone())
                .map_or(Group::Chats, Group::Folder);
            self.folded_groups.remove(&group);
        }
        self.history = None;
        if self.search_open {
            self.search_open = false;
            self.search.update(cx, |input, cx| input.clear(cx));
        }
        self.list_state.scroll_to(ListOffset::default());
        self.mark_dirty(cx);
    }

    /// A saved Space owns its cards. A split spanning projects is reachable
    /// in each relevant group. Only its threads in that workspace count.
    fn local_buckets<'a>(&self, s: &'a Sessions, query: Option<&str>) -> Vec<Bucket<'a>> {
        let home = crate::platform::paths::home_dir();
        let mut buckets = vec![Bucket::new(
            Group::Chats,
            tr("puppytwo.sidebar.chats").into(),
            self.folded_groups.contains(&Group::Chats),
        )];
        let mut saved: Vec<_> = s
            .library()
            .session_groups_of(&Machine::Local)
            .map(|space| {
                Bucket::new(
                    Group::Space(space.id.clone()),
                    space.name.clone(),
                    space.folded,
                )
            })
            .collect();
        let spaces: HashMap<_, _> = s
            .library()
            .session_groups_of(&Machine::Local)
            .enumerate()
            .map(|(i, sp)| (sp.id.as_str(), i))
            .collect();
        let mut folders = HashMap::new();
        for card in &s.library().cards {
            if !card.machine.is_local()
                || !s.listed(card)
                || (self.local_only_filter && s.is_card_remote_initiated(card))
            {
                continue;
            }
            if let Some(id) = card.space.as_deref().and_then(|id| spaces.get(id)) {
                saved[*id].cards.push(card);
                continue;
            }
            let mut placed = HashSet::new();
            let mut place = |pane: &'a crate::app::sessions::Session| {
                let index = match pane
                    .folder
                    .as_deref()
                    .filter(|p| p.is_absolute() && *p != home)
                {
                    None => 0,
                    Some(root) => *folders.entry(root).or_insert_with(|| {
                        let key = Group::Folder(root.to_owned());
                        let name = root
                            .file_name()
                            .unwrap_or(root.as_os_str())
                            .to_string_lossy()
                            .into_owned();
                        let folded = self.folded_groups.contains(&key);
                        buckets.push(Bucket::new(key, name, folded));
                        buckets.len() - 1
                    }),
                };
                if placed.insert(index) {
                    buckets[index].cards.push(card);
                }
            };
            let mut threads = card
                .sessions
                .iter()
                .filter(|pane| pane.thread_id().is_some())
                .peekable();
            if threads.peek().is_some() {
                threads.for_each(place);
            } else if let Some(pane) = card
                .sessions
                .iter()
                .find(|p| !p.is_draft())
                .or_else(|| card.sessions.first())
            {
                place(pane);
            }
        }
        buckets.extend(saved);
        // Rank before filtering so a search cannot reorder groups. Stable ties
        // preserve the legacy library order until the first user send.
        buckets.sort_by_cached_key(|b| std::cmp::Reverse(b.rank()));
        if let Some(q) = query {
            for bucket in &mut buckets {
                if !bucket.name.to_lowercase().contains(q) {
                    bucket.cards.retain(|c| Self::card_matches(s, c, q));
                }
            }
            buckets.retain(|b| !b.cards.is_empty());
        }
        buckets
    }

    pub(super) fn local_layout(
        &self,
        mut builder: LayoutBuilder,
        s: &Sessions,
        query: Option<&str>,
        style: CardRowStyle,
        stride: f32,
    ) -> SidebarLayout {
        let mut buckets = self.local_buckets(s, query);
        let mut leaves = HashMap::new();
        for b in &buckets {
            if matches!(b.key, Group::Folder(_)) {
                *leaves.entry(b.name.clone()).or_insert(0usize) += 1;
            }
        }
        let browsing = self.search_open;
        if !browsing {
            // Keep a newly created Space reachable while its inline editor is open.
            let editing = self.renaming.as_ref().and_then(|(n, _)| match n {
                Naming::Space(id) => Some(Group::Space(id.clone())),
                Naming::Card(id) => buckets
                    .iter()
                    .find(|b| b.cards.iter().any(|c| c.id == *id))
                    .map(|b| b.key.clone()),
            });
            let mut left =
                PROJECT_LIMIT
                    - usize::from(editing.as_ref().is_some_and(|g| {
                        *g != Group::Chats && buckets.iter().any(|b| b.key == *g)
                    }));
            buckets.retain(|b| {
                if b.key == Group::Chats || Some(&b.key) == editing.as_ref() {
                    return true;
                }
                if left == 0 {
                    return false;
                }
                left -= 1;
                true
            });
        }
        let height = builder.group_heading_height();
        let placeholders = buckets
            .iter()
            .filter(|b| !b.folded && b.cards.is_empty() && matches!(b.key, Group::Space(_)))
            .count();
        let available = self.group_viewport
            - height * buckets.len() as f32
            - BOTTOM_PAD
            - placeholders as f32 * SPACE_EMPTY_HEIGHT;
        let sizes: Vec<_> = buckets
            .iter()
            .map(|b| {
                if b.folded && !browsing {
                    0
                } else {
                    b.cards.len()
                }
            })
            .collect();
        let slots = if browsing {
            sizes
        } else {
            previews(&sizes, (available / stride.max(1.)) as usize)
        };
        let mut sections = HashMap::new();
        let mut display_index = 0;
        let home = crate::platform::paths::home_dir();
        let mut rendered = HashSet::new();
        let mut headings = HashSet::new();
        for (b, limit) in buckets.into_iter().zip(slots) {
            let folded = b.folded && !browsing;
            let mut place = Place::loose(Machine::Local);
            let mut parent = None;
            let mut heading_id = String::new();
            let (row_key, kind) = match &b.key {
                Group::Chats => (
                    "local:home".into(),
                    SidebarRowKind::ChatsHeading {
                        machine: Machine::Local,
                        key: "rail-chats-local".into(),
                        indent: 0.,
                    },
                ),
                Group::Folder(path) => {
                    if leaves[&b.name] > 1 {
                        parent = path
                            .parent()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned());
                    }
                    let card = b.cards[0].id.clone();
                    heading_id = if headings.insert(card.clone()) {
                        card.clone()
                    } else {
                        format!(
                            "{card}-{}",
                            blake3::hash(path.as_os_str().as_encoded_bytes()).to_hex()
                        )
                    };
                    (
                        format!("local-path:{heading_id}"),
                        SidebarRowKind::PathHeading(PathHeading::Folder {
                            name: b.name.clone(),
                            parent: parent.clone(),
                            path: path.clone(),
                            card,
                        }),
                    )
                }
                Group::Space(id) => {
                    place.space = Some(id.clone());
                    (
                        format!("space-heading:{id}"),
                        SidebarRowKind::SpaceHeading {
                            space_id: id.clone(),
                            machine: Machine::Local,
                            name: b.name.clone(),
                            folded,
                            summary: Self::summary(s, b.cards.iter().copied()),
                            frame: motion::DisclosureFrame {
                                openness: if folded { 0. } else { 1. },
                                animating: false,
                                closing_ghost: false,
                            },
                            indent: 0.,
                        },
                    )
                }
            };
            builder.push_row(row_key.clone(), height, kind);
            if !folded
                && b.cards.is_empty()
                && let Group::Space(id) = &b.key
            {
                builder.push_row(
                    format!("space-empty:{id}"),
                    SPACE_EMPTY_HEIGHT,
                    SidebarRowKind::EmptySpace {
                        place: place.clone(),
                        space_id: id.clone(),
                        indent: 0.,
                    },
                );
            }
            for card in b.cards.iter().take(limit) {
                builder.push_row(
                    if rendered.insert(card.id.as_str()) {
                        format!("card:{}", card.id)
                    } else {
                        format!("{row_key}:card:{}", card.id)
                    },
                    stride,
                    SidebarRowKind::Card {
                        card_id: card.id.clone(),
                        place: place.clone(),
                        display_index,
                        style,
                        indent: 0.,
                        subtitle: None,
                    },
                );
                display_index += 1;
            }
            let hidden_mark = b
                .cards
                .iter()
                .skip(limit)
                .filter_map(|c| s.card_mark(c))
                .max();
            sections.insert(
                row_key,
                Section {
                    chat_count: b.chat_count(&home),
                    heading_id,
                    key: b.key,
                    name: b.name,
                    parent,
                    folded,
                    hidden_mark,
                    cards: b.cards.into_iter().map(|c| c.id.clone()).collect(),
                },
            );
        }
        if query.is_some() && display_index == 0 {
            builder.push_row(
                "search:no-matches".into(),
                SEARCH_HEIGHT,
                SidebarRowKind::NoMatches,
            );
        }
        builder.push_row(
            "list:bottom-pad".into(),
            BOTTOM_PAD,
            SidebarRowKind::BottomPad,
        );
        let mut layout = builder.finish();
        layout.sections = sections;
        layout
    }

    pub(super) fn recent_heading(
        &self,
        section: &Section,
        s: &Sessions,
        t: &Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let metrics = self
            .layout
            .mode
            .group_heading
            .expect("local grouped layout");
        let (id, selector) = match &section.key {
            Group::Chats => (
                "home".to_owned(),
                "agent-sidebar-heading-rail-chats-local".to_owned(),
            ),
            Group::Folder(_) => {
                let id = format!("local-{}", section.heading_id);
                let selector = format!("agent-sidebar-path-{id}");
                (id, selector)
            }
            Group::Space(space) => (space.clone(), format!("agent-sidebar-heading-{space}")),
        };
        let generation = s.context().generation();
        let fold = section.key.clone();
        let new = fold.clone();
        let history = fold.clone();
        let count = section.chat_count;
        let count_id = format!("agent-sidebar-group-count-{id}");
        let new_id = format!("agent-sidebar-group-new-{id}");
        let hover = t.hover;
        let ink = t.ink_tertiary();
        let folded = section.folded;
        let space = match &section.key {
            Group::Space(id) => Some(id.clone()),
            _ => None,
        };
        h_flex()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .w_full()
            .min_w_0()
            .h(px(metrics.height))
            .pl(px(metrics.padding))
            .pr(px(visuals::spacing().tight))
            .items_center()
            .gap(px(visuals::spacing().tight))
            .text_size(px((theme::ty().left.content - 1.).max(11.)))
            .text_color(theme::location_ink(t))
            .when_some(space.clone(), |d, space| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_menu(MenuTarget::Space(space.clone()), e.position, cx);
                    }),
                )
            })
            .child(
                h_flex()
                    .id(SharedString::from(format!("agent-sidebar-group-fold-{id}")))
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .items_center()
                    .gap(px(visuals::spacing().tight))
                    .cursor(theme::clickable_cursor())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.sessions.read(cx).context().is_current(generation)
                            || this.search_open
                        {
                            return;
                        }
                        if let Group::Space(id) = &fold {
                            this.sessions
                                .update(cx, |s, cx| s.fold_session_group(id, !folded, cx));
                        } else if !this.folded_groups.remove(&fold) {
                            this.folded_groups.insert(fold.clone());
                        }
                        this.mark_dirty(cx);
                    }))
                    .child(div().min_w_0().truncate().child(section.name.clone()))
                    .when_some(section.parent.clone(), |d, parent| {
                        d.child(div().min_w_0().truncate().text_color(ink).child(parent))
                    })
                    .when(!self.search_open, |d| {
                        d.child(
                            Icon::new("chevron-right")
                                .rotate(if folded {
                                    0.
                                } else {
                                    std::f32::consts::FRAC_PI_2
                                })
                                .with_size(px(visuals::sidebar().detail_icon))
                                .stroke(visuals::sidebar().disclosure_stroke)
                                .color(ink),
                        )
                    }),
            )
            .when_some(section.hidden_mark, |d, mark| {
                d.child(Self::status_mark(
                    mark,
                    &format!("group-{id}"),
                    visuals::sidebar().detail_icon,
                ))
            })
            .when(count > 0, |d| {
                d.child(
                    h_flex()
                        .id(SharedString::from(count_id.clone()))
                        .debug_selector(move || count_id.clone())
                        .h_full()
                        .flex_shrink_0()
                        .items_center()
                        .px(px(visuals::spacing().tight))
                        .rounded(px(visuals::corners().button))
                        .hover(move |d| d.bg(hover))
                        .text_color(ink)
                        .text_size(px(theme::ty().left.meta))
                        .cursor(theme::clickable_cursor())
                        .child(count.to_string())
                        .tooltip(tooltip(tr("native.launcher.allHistory")))
                        .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                            if this.sessions.read(cx).context().is_current(generation) {
                                this.open_group_history(history.clone(), e.position(), window, cx);
                            }
                        })),
                )
            })
            .when_some(space, |d, space| {
                d.child(
                    RowActionButton::more(SharedString::from(format!(
                        "agent-sidebar-space-more-{space}"
                    )))
                    .quiet()
                    .label(tr("puppytwo.sidebar.more"))
                    .on_click(cx.listener(
                        move |this, e: &ClickEvent, _, cx| {
                            this.open_menu(MenuTarget::Space(space.clone()), e.position(), cx)
                        },
                    )),
                )
            })
            .child(
                div().debug_selector(move || new_id.clone()).child(
                    RowActionButton::new(
                        SharedString::from(format!("agent-sidebar-group-add-{id}")),
                        Icon::new("plus")
                            .small()
                            .stroke(visuals::sidebar().action_stroke),
                    )
                    .quiet()
                    .label(tr("puppytwo.sidebar.newChatHere"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.sessions.read(cx).context().is_current(generation) {
                            return;
                        }
                        match &new {
                            Group::Chats => this.new_local_chat(window, cx),
                            Group::Folder(root) => this
                                .sessions
                                .update(cx, |s, cx| s.local_launcher_at(root.clone(), window, cx)),
                            Group::Space(id) => this.new_session(Some(id.clone()), window, cx),
                        }
                    })),
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/agent_sidebar/recent.rs"]
mod unit_tests;
