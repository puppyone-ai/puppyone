//! A projection of the library, not a second collection of sessions.
//! The virtual list, not a per-project cap, limits the number of mounted rows.
use super::layout::{CardRowStyle, LayoutBuilder, SidebarLayout, SidebarRowKind};
use super::path_groups::PathHeading;
use super::*;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Group {
    Chats,
    Folder(PathBuf),
    Remote { device: String, project: String },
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
    project: Option<(&'a str, &'a crate::app::sessions::ProjectView)>,
    folded: bool,
}

impl<'a> Bucket<'a> {
    fn new(key: Group, name: String, folded: bool) -> Self {
        Self {
            key,
            name,
            cards: Vec::new(),
            project: None,
            folded,
        }
    }
    fn chat_count(&self, home: &std::path::Path) -> usize {
        self.cards
            .iter()
            .flat_map(|c| &c.sessions)
            .filter(|s| {
                if let Some((id, view)) = self.project {
                    return s.remote_folder == view.folder
                        && s.thread_id()
                            .and_then(|sid| view.rows.get(sid))
                            .is_some_and(|(group, _)| group == id);
                }
                let folder = s
                    .folder
                    .as_deref()
                    .filter(|p| p.is_absolute() && *p != home);
                match &self.key {
                    Group::Chats => folder.is_none(),
                    Group::Folder(root) => folder == Some(root.as_path()),
                    Group::Space(_) | Group::Remote { .. } => true,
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

impl AgentSidebar {
    #[cfg(test)]
    pub(in crate::app) fn grouped_rows_for_test(&self) -> Vec<String> {
        self.layout
            .rows
            .iter()
            .filter_map(|row| match &row.kind {
                SidebarRowKind::Card { card_id, .. } => Some(card_id.clone()),
                _ => None,
            })
            .collect()
    }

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
            if !card.machine.is_local() || !s.listed(card) {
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

    /// Only the Host assigns saved chats. Unsent panes, terminals and legacy
    /// records keep the existing client-side projection until a binding arrives.
    fn host_buckets<'a>(
        &self,
        s: &'a Sessions,
        machine: &Machine,
        query: Option<&str>,
    ) -> Vec<Bucket<'a>> {
        use po_contracts::agent::contract::chat_directory::ProjectKind;
        let Some(view) = s.project_view(machine) else {
            return self.local_buckets(s, query);
        };
        let mut rows = HashMap::<&str, Vec<(usize, &Card)>>::new();
        let mut paths = HashMap::new();
        let mut unbound = Vec::new();
        for card in s
            .library()
            .cards
            .iter()
            .filter(|c| &c.machine == machine && s.listed(c))
        {
            let mut seen = HashSet::new();
            for pane in card
                .sessions
                .iter()
                .filter(|p| p.remote_folder == view.folder)
            {
                if let Some((id, pos)) = pane.thread_id().and_then(|sid| view.rows.get(sid))
                    && seen.insert(id)
                {
                    rows.entry(id).or_default().push((*pos, card));
                    if let Some(path) = &pane.folder {
                        paths.insert(id.as_str(), path);
                    }
                }
            }
            if seen.is_empty() && (!machine.is_remote() || s.pending_remote_card(card)) {
                unbound.push(card);
            }
        }
        let mut buckets = Vec::new();
        for project in &view.groups {
            let name = if project.kind == ProjectKind::Chats {
                tr("puppytwo.sidebar.chats").to_string()
            } else {
                project.name.clone()
            };
            let key = match (&project.kind, machine) {
                (ProjectKind::Custom, Machine::Remote(device)) => {
                    Group::Space(format!("host:{device}:{}", project.id))
                }
                (ProjectKind::Custom, _) => Group::Space(project.id.clone()),
                (_, Machine::Remote(device)) => Group::Remote {
                    device: device.clone(),
                    project: project.id.clone(),
                },
                (ProjectKind::Chats, _) => Group::Chats,
                (ProjectKind::Workspace, _) => {
                    let Some(path) = paths.get(project.id.as_str()) else {
                        continue;
                    };
                    Group::Folder((*path).clone())
                }
            };
            let folded = if let Group::Space(space) = &key {
                s.library().space(space).is_some_and(|g| g.folded)
            } else {
                self.folded_groups.contains(&key)
            };
            let mut bucket = Bucket::new(key, name, folded);
            bucket.project = Some((&project.id, view));
            let mut members = rows.remove(project.id.as_str()).unwrap_or_default();
            members.sort_by_key(|(i, _)| *i);
            bucket.cards = members.into_iter().map(|(_, c)| c).collect();
            buckets.push(bucket);
        }
        if machine.is_local() && !buckets.iter().any(|b| matches!(b.key, Group::Chats)) {
            buckets.insert(
                0,
                Bucket::new(
                    Group::Chats,
                    tr("puppytwo.sidebar.chats").into(),
                    self.folded_groups.contains(&Group::Chats),
                ),
            );
        }
        // Keep optimistic edits and panes not yet committed by the Host visible.
        let mut positions: HashMap<_, _> = buckets
            .iter()
            .enumerate()
            .map(|(i, b)| (b.key.clone(), i))
            .collect();
        for space in s.library().session_groups_of(machine) {
            let key = Group::Space(space.id.clone());
            if !positions.contains_key(&key) {
                positions.insert(key.clone(), buckets.len());
                buckets.push(Bucket::new(key, space.name.clone(), space.folded));
            }
        }
        let home = crate::platform::paths::home_dir();
        for card in unbound {
            let Some(pane) = card
                .sessions
                .iter()
                .find(|p| p.remote_folder == view.folder)
            else {
                continue;
            };
            let key = if let Some(id) = &card.space {
                Group::Space(id.clone())
            } else if let Machine::Remote(device) = machine {
                Group::Remote {
                    device: device.clone(),
                    project: "home".into(),
                }
            } else if let Some(path) = pane.folder.as_ref().filter(|p| **p != home) {
                Group::Folder(path.clone())
            } else {
                Group::Chats
            };
            if let Group::Folder(path) = &key
                && !positions.contains_key(&key)
            {
                positions.insert(key.clone(), buckets.len());
                buckets.push(Bucket::new(
                    key.clone(),
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    self.folded_groups.contains(&key),
                ));
            }
            if let Some(index) = positions.get(&key) {
                buckets[*index].cards.push(card);
            }
        }
        if let Some(q) = query {
            for b in &mut buckets {
                if !b.name.to_lowercase().contains(q) {
                    b.cards.retain(|c| Self::card_matches(s, c, q));
                }
            }
            buckets.retain(|b| !b.cards.is_empty());
        }
        buckets
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn grouped_layout(
        &self,
        mut builder: LayoutBuilder,
        s: &Sessions,
        query: Option<&str>,
        style: CardRowStyle,
        stride: f32,
        desc: &super::model::MachineDescriptor,
        cx: &App,
    ) -> SidebarLayout {
        let machine = &desc.machine;
        let buckets = self.host_buckets(s, machine, query);
        let mut leaves = HashMap::new();
        for b in &buckets {
            if matches!(b.key, Group::Folder(_)) {
                *leaves.entry(b.name.clone()).or_insert(0usize) += 1;
            }
        }
        let browsing = self.search_open;
        let height = builder.group_heading_height();
        let mut sections = HashMap::new();
        let mut display_index = 0;
        let home = crate::platform::paths::home_dir();
        let mut rendered = HashSet::new();
        let mut headings = HashSet::new();
        for b in buckets {
            let folded = b.folded && !browsing;
            let limit = if folded { 0 } else { b.cards.len() };
            let mut place = Place::loose(machine.clone());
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
                Group::Remote { device, project } => {
                    let key = format!("remote-project:{device}:{project}");
                    (
                        key.clone(),
                        SidebarRowKind::ChatsHeading {
                            machine: machine.clone(),
                            key,
                            indent: 0.,
                        },
                    )
                }
                Group::Space(id) => {
                    place.space = Some(id.clone());
                    (
                        format!("space-heading:{id}"),
                        SidebarRowKind::SpaceHeading {
                            space_id: id.clone(),
                            machine: machine.clone(),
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
        if desc.is_remote() {
            self.append_path_groups(
                &mut builder,
                s,
                desc,
                style,
                stride,
                query,
                &mut display_index,
                cx,
            );
        }
        if query.is_some() && display_index == 0 {
            builder.push_row(
                "search:no-matches".into(),
                SEARCH_HEIGHT,
                SidebarRowKind::NoMatches,
            );
        }
        builder.push_bottom_pad();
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
        let metrics = self.layout.mode.group_heading.expect("grouped layout");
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
            Group::Remote { device, project } => {
                let id = format!("remote-{device}-{project}");
                (id.clone(), format!("agent-sidebar-path-{id}"))
            }
            Group::Space(space) => (space.clone(), format!("agent-sidebar-heading-{space}")),
        };
        let generation = s.context().generation();
        let fold = section.key.clone();
        let new = fold.clone();
        let history = fold.clone();
        // The computer's pencil already starts a home chat. Other groups
        // retain their own target-specific Add button, including remote roots.
        let home = matches!(section.key, Group::Chats)
            || matches!(&section.key, Group::Remote { project, .. } if project == "home");
        let search = home
            && self.view.machine_header.as_ref().is_some_and(|header| {
                use po_ui_templates::sidebar::Button;
                let buttons = header.after_title.iter().chain(&header.trailing);
                buttons.clone().any(|b| *b == Button::NewChat)
                    && !buttons.clone().any(|b| *b == Button::Search)
            });
        let arrow = format!("agent-sidebar-group-chevron-{id}");
        let label = format!("agent-sidebar-group-label-{id}");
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
                    .items_center()
                    .flex_1()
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
                    .child(
                        div()
                            .debug_selector(move || arrow.clone())
                            .flex_none()
                            .w(px(ROW_MARK))
                            .h(px(visuals::sidebar().mark_size))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(!self.search_open, |d| {
                                d.child(
                                    Icon::new("chevron-right")
                                        .rotate(if folded {
                                            0.
                                        } else {
                                            std::f32::consts::FRAC_PI_2
                                        })
                                        .with_size(px(visuals::sidebar().mark_size))
                                        .stroke(visuals::sidebar().disclosure_stroke)
                                        .color(theme::location_ink(t)),
                                )
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .pl(px((self.identity_gap() - visuals::spacing().tight).max(0.)))
                            .child(
                                self.group_label(section.name.clone(), t)
                                    .debug_selector(move || label.clone()),
                            ),
                    )
                    .when_some(section.parent.clone(), |d, parent| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(theme::ty().left.meta))
                                .text_color(ink)
                                .child(parent),
                        )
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
                                    cx.stop_propagation();
                                    if this.sessions.read(cx).context().is_current(generation) {
                                        this.open_group_history(
                                            history.clone(),
                                            e.position(),
                                            window,
                                            cx,
                                        );
                                    }
                                })),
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
            .when(
                matches!(section.key, Group::Chats) && !self.search_open,
                |d| d.child(self.new_group_button(Machine::Local, cx)),
            )
            .when(search && !self.search_open, |d| {
                d.child(
                    div()
                        .debug_selector(|| "agent-sidebar-group-search".into())
                        .child(
                            RowActionButton::new(
                                "agent-sidebar-chats-search",
                                Icon::new("search")
                                    .small()
                                    .stroke(visuals::sidebar().action_stroke),
                            )
                            .quiet()
                            .label(tr("puppytwo.sidebar.search"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.focus_search(window, cx)),
                            ),
                        ),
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
            // A folder label is not an executable grant. Never launch a child
            // project's new chat in the parent home by mistake.
            .when(
                !search
                    && !matches!(new, Group::Chats)
                    && (home || !matches!(&new, Group::Remote { .. })),
                |d| {
                    d.child(
                        div().debug_selector(move || new_id.clone()).child(
                            RowActionButton::new(
                                SharedString::from(format!("agent-sidebar-group-add-{id}")),
                                Icon::new("plus")
                                    .small()
                                    .stroke(visuals::sidebar().action_stroke),
                            )
                            .quiet()
                            .label(tr("puppytwo.sidebar.newChatHere"))
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    if !this.sessions.read(cx).context().is_current(generation) {
                                        return;
                                    }
                                    match &new {
                                        Group::Remote { device, .. } => {
                                            this.new_remote_chat(device.clone(), window, cx)
                                        }
                                        Group::Chats => this.new_local_chat(window, cx),
                                        Group::Folder(root) => this.sessions.update(cx, |s, cx| {
                                            s.local_launcher_at(root.clone(), window, cx)
                                        }),
                                        Group::Space(id) => {
                                            this.new_session(Some(id.clone()), window, cx)
                                        }
                                    }
                                },
                            )),
                        ),
                    )
                },
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/agent_sidebar/recent.rs"]
mod unit_tests;
