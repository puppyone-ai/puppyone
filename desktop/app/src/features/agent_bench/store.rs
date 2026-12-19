//! `ProjectWorkbenchStore`: each project's tabs and what fills them, what
//! the shell places, closes and reopens, how much a contribution may hold,
//! and the saved state.
use super::*;

/// One tab of the window's global tab container, for Puppy Two's sidebar,
/// which lists every tab under one of its cards.
#[derive(Clone, Debug, PartialEq)]
pub struct GlobalTab {
    /// The group showing it; `None` while its card is not shown (it keeps
    /// running unseen).
    pub group: Option<Id>,
    pub tab: Id,
    /// The folder the tab's item works in.
    pub root: PathBuf,
    pub launcher: bool,
    /// What the tab holds once it is no launcher, and how that stands
    /// (`None` while saved and not yet reopened).
    pub kind: Option<ItemKind>,
    pub status: Option<ItemStatus>,
    pub active: bool,
    pub running: bool,
    /// The item waits for the user (an approval or a question).
    pub waiting: bool,
    pub title: String,
    /// `title` is the item's own, not a stand-in while it loads.
    pub own_title: bool,
    pub icon_key: Option<String>,
    /// What the tab is saved as; a launcher has none.
    pub retained: Option<RetainedItem>,
}

impl AgentBench {
    /// Resolve a submission by its actual source, never the active pane.
    pub(crate) fn global_tab_for_view(&self, view: EntityId) -> Option<Id> {
        self.projects
            .get(&global_tab_store_key())?
            .content
            .iter()
            .find_map(|(&id, content)| {
                (content.item()?.view().entity_id() == view).then_some(id)
            })
    }

    /// Every tab of the global container, shown or not, by id.
    pub fn global_tabs(&self, cx: &App) -> Vec<GlobalTab> {
        let key = global_tab_store_key();
        let Some(p) = self.projects.get(&key) else {
            return Vec::new();
        };
        let shown = self.root.as_ref() == Some(&key);
        let mut tabs: Vec<Id> = p.content.keys().copied().collect();
        tabs.sort_unstable();
        let mut out = Vec::new();
        for tab in tabs {
            let (Some(content), Some(root)) = (
                p.content.get(&tab),
                p.tab_roots.get(&tab).or(self.default_root.as_ref()),
            ) else {
                continue;
            };
            let group = p
                .layout
                .groups
                .iter()
                .find(|(_, g)| g.tabs.contains(&tab))
                .map(|(id, g)| (*id, g.active == Some(tab)));
            let mut entry = GlobalTab {
                group: group.map(|(id, _)| id),
                tab,
                root: root.clone(),
                launcher: false,
                kind: None,
                status: None,
                active: shown
                    && group.is_some_and(|(id, active)| active && id == p.layout.active_group),
                running: false,
                waiting: false,
                title: String::new(),
                own_title: false,
                icon_key: None,
                retained: None,
            };
            match content {
                Content::Launcher | Content::Retained(RetainedItem::Launcher) => {
                    entry.launcher = true;
                }
                Content::Retained(item) => {
                    entry.title = item.title();
                    entry.kind = item.kind();
                    entry.icon_key = item.provider_icon_key();
                    entry.retained = Some(item.clone());
                }
                Content::Item { item, .. } => {
                    let snapshot = item.snapshot(cx);
                    entry.kind = Some(item.kind());
                    entry.status = Some(snapshot.status);
                    entry.running = snapshot.running;
                    entry.waiting = snapshot.waiting;
                    entry.title = snapshot.title;
                    entry.own_title = snapshot.own_title;
                    entry.icon_key = snapshot.icon_key;
                    entry.retained = Some(item.retained(cx));
                }
            }
            out.push(entry);
        }
        out
    }

    /// Shows the global container's panes as `tree` lays them out, `active`
    /// focused; its other tabs keep running unseen. Panes whose tab is gone
    /// are left out.
    pub fn show_panes(
        &mut self,
        tree: Option<&PaneTree>,
        active: Option<Id>,
        cx: &mut Context<Self>,
    ) {
        if !self.is_showing_global() {
            return;
        }
        let Some(p) = self.project_mut() else {
            return;
        };
        let tree = tree.and_then(|t| t.keep(&|tab| p.content.contains_key(&tab)));
        let shown = p.layout.pane_tree();
        let same = match (&tree, &shown) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        if same
            && active.is_none_or(|a| {
                p.layout
                    .groups
                    .get(&p.layout.active_group)
                    .is_some_and(|g| g.active == Some(a))
            })
        {
            return;
        }
        let next = p
            .content
            .keys()
            .copied()
            .max()
            .map_or(0, |id| id + 1)
            .max(p.layout.next_id());
        p.layout = Layout::from_tree(tree.as_ref(), active, next);
        p.loading = false;
        p.ensure_tab_on_load = false;
        if tree.is_some() {
            self.pending_card = None;
        }
        self.bounds.clear();
        self.overflow = None;
        self.context_menu = None;
        self.pane_drop = None;
        cx.notify();
    }

    /// Sets (or clears) the pending-card placeholder shown when a clicked
    /// historical card's target runtime is still connecting.
    pub fn set_pending_card(&mut self, pending: Option<PendingCard>, cx: &mut Context<Self>) {
        if self.pending_card != pending {
            self.pending_card = pending;
            cx.notify();
        }
    }

    /// The global container's panes as they show.
    pub fn shown_panes(&self) -> Option<PaneTree> {
        if !self.is_showing_global() {
            return None;
        }
        self.project()?.layout.pane_tree()
    }

    /// A new tab of the global container that reopens `item` in `root`.
    pub fn open_retained(
        &mut self,
        root: PathBuf,
        item: RetainedItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Id, Id)> {
        if !self.global_tabs || matches!(item, RetainedItem::Launcher) {
            return None;
        }
        self.ensure_global_container(root.clone());
        let (group, tab) = {
            let p = self.project_mut()?;
            p.loading = false;
            p.ensure_tab_on_load = false;
            let group = p.layout.active_group;
            let tab = p.layout.add(group);
            p.content.insert(tab, Content::Retained(item.clone()));
            p.tab_roots.insert(tab, root);
            p.layout.activate(group, tab);
            (group, tab)
        };
        self.reopen(group, tab, item, window, cx);
        Some((group, tab))
    }

    /// Updates the project/machine root bound to `tab` in the global container
    /// (works for both blank launchers and live tabs when switching targets in
    /// place without recreating the tab).
    pub fn set_tab_root(&mut self, tab: Id, root: PathBuf, cx: &mut Context<Self>) -> bool {
        if !self.is_showing_global() {
            return false;
        }
        let Some(p) = self.project_mut() else {
            return false;
        };
        if !p.content.contains_key(&tab) || p.tab_roots.get(&tab) == Some(&root) {
            return false;
        }
        p.tab_roots.insert(tab, root);
        cx.notify();
        true
    }

    /// A launcher tab of the global container now starts its item in `root`.
    pub fn set_launcher_root(&mut self, tab: Id, root: PathBuf, cx: &mut Context<Self>) -> bool {
        if !self.is_showing_global() {
            return false;
        }
        let Some(p) = self.project_mut() else {
            return false;
        };
        if !matches!(p.content.get(&tab), Some(Content::Launcher)) || p.preparing.has_tab(tab) {
            return false;
        }
        if p.tab_roots.get(&tab) == Some(&root) {
            return false;
        }
        p.tab_roots.insert(tab, root);
        cx.notify();
        true
    }

    /// Returns `(group, tab)` if the currently active tab is a non-preparing
    /// blank `Content::Launcher`.
    pub fn active_blank_launcher(&self) -> Option<(Id, Id)> {
        let p = self.project()?;
        let gid = p.layout.active_group;
        let tab = p.layout.groups.get(&gid)?.active?;
        (matches!(p.content.get(&tab), Some(Content::Launcher)) && !p.preparing.has_tab(tab))
            .then_some((gid, tab))
    }

    /// Project root bound to `tab` in the active workbench container.
    pub fn tab_root(&self, tab: Id) -> Option<&PathBuf> {
        if self.is_showing_global() {
            return self
                .project()
                .and_then(|p| p.tab_roots.get(&tab))
                .or(self.default_root.as_ref());
        }
        self.root.as_ref()
    }

    fn active_tab_root(&self) -> Option<&PathBuf> {
        if !self.is_showing_global() {
            return self.root.as_ref();
        }
        let p = self.project()?;
        let active_tab = p.layout.groups.get(&p.layout.active_group)?.active?;
        p.tab_roots.get(&active_tab).or(self.default_root.as_ref())
    }

    /// Ensures the global temporary tab container exists and is shown, bound by
    /// default to `root`, without replacing any open temporary tabs.
    fn ensure_global_container(&mut self, root: PathBuf) {
        let key = global_tab_store_key();
        let is_cloud =
            crate::workspace::machine::ConnectionTarget::cloud_project_from_tab_root(&root)
                .is_some();
        if !is_cloud {
            self.default_root = Some(root.clone());
        } else if self.default_root.is_none() {
            self.default_root = Some(crate::platform::paths::home_dir());
        }
        let fallback_root = self
            .default_root
            .clone()
            .unwrap_or_else(crate::platform::paths::home_dir);
        let project = self.projects.entry(key.clone()).or_insert_with(|| Project {
            loading: false,
            ..Default::default()
        });
        project.loading = false;
        // Backfill any unowned tabs (e.g. created before the first project entered).
        let unowned: Vec<Id> = project
            .content
            .keys()
            .copied()
            .filter(|id| !project.tab_roots.contains_key(id))
            .collect();
        for id in unowned {
            project.tab_roots.insert(id, fallback_root.clone());
        }
        if self.root.as_ref() != Some(&key) {
            self.context_menu = None;
        }
        self.root = Some(key);
    }

    /// Opens (or reuses an untouched blank launcher for) a temporary tab bound
    /// to `root` in the global top tab bar, without disturbing other open tabs.
    /// Does not synchronously call back into `host.focus_launcher` so callers
    /// inside `AgentBenchLauncher` can focus safely without re-entrant updates.
    pub fn open_tab_for_project(
        &mut self,
        root: PathBuf,
        reuse_active_blank: bool,
        cx: &mut Context<Self>,
    ) -> Option<(Id, Id)> {
        let global_tabs = self.global_tabs;
        if global_tabs {
            self.ensure_global_container(root.clone());
        } else {
            self.attach(root.clone(), cx);
        }
        let existing = reuse_active_blank
            .then(|| self.active_blank_launcher())
            .flatten();
        let (group, tab) = if let Some((gid, tab)) = existing {
            if let Some(p) = self.project_mut() {
                p.loading = false;
                p.ensure_tab_on_load = false;
                if global_tabs {
                    p.tab_roots.insert(tab, root);
                }
                p.layout.activate(gid, tab);
            }
            (gid, tab)
        } else {
            let gid = self.project()?.layout.active_group;
            let tab = {
                let p = self.project_mut()?;
                p.loading = false;
                p.ensure_tab_on_load = false;
                let id = p.layout.add(gid);
                p.content.insert(id, Content::Launcher);
                if global_tabs {
                    p.tab_roots.insert(id, root);
                }
                p.layout.activate(gid, id);
                id
            };
            (gid, tab)
        };
        cx.notify();
        Some((group, tab))
    }

    /// Closes `tab` through the normal close barrier (prompting if running).
    pub fn close_tab(&mut self, tab: Id, cx: &mut Context<Self>) {
        self.close(tab, false, cx);
    }

    /// Closes an untouched draft tab during an atomic card transition without
    /// emitting [`AgentBenchEvent::ClosedLastTab`], preventing the shell from
    /// spawning a ghost blank conversation mid-switch.
    pub fn close_tab_silently(&mut self, tab: Id, cx: &mut Context<Self>) {
        let prev = std::mem::replace(&mut self.suppress_closed_last, true);
        self.close(tab, false, cx);
        self.suppress_closed_last = prev;
    }

    /// The shown project's active group id, if a project is attached.
    #[allow(dead_code)]
    pub fn active_group_id(&self) -> Option<Id> {
        self.project().map(|p| p.layout.active_group)
    }

    /// The project at `root` is shown (a local folder, or in legacy mode a
    /// hosted Project's Agent location). In global-tabs mode, keeps all open
    /// temporary tabs intact across projects.
    pub fn show(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.global_tabs {
            self.ensure_global_container(root);
            self.confirm = None;
            self.bounds.clear();
            self.overflow = None;
            cx.notify();
            return;
        }
        self.attach(root, cx);
    }

    /// Shows an isolated per-project container (used for hosted Cloud projects
    /// so hosted tabs stay separated from local cross-project temporary tabs).
    pub fn show_isolated(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.attach(root, cx);
    }

    /// The active tab's project root (or fallback default root in global-tabs
    /// mode).
    pub fn root(&self) -> Option<&PathBuf> {
        if self.is_showing_global() {
            return self.active_tab_root().or(self.default_root.as_ref());
        }
        self.root.as_ref()
    }

    /// Sorted list of all real project roots referenced by open tabs in this
    /// workbench.
    pub fn open_roots(&self) -> Vec<PathBuf> {
        let global_key = global_tab_store_key();
        let mut set = std::collections::BTreeSet::new();
        if let Some(default_root) = &self.default_root {
            set.insert(default_root.clone());
        }
        for (key, project) in &self.projects {
            if key == &global_key {
                for root in project.tab_roots.values() {
                    set.insert(root.clone());
                }
            } else {
                set.insert(key.clone());
            }
        }
        set.into_iter().collect()
    }

    /// Prepares a `(group, launcher_tab)` slot in the shown project's active
    /// group for a new item, cancelling any initial restore if just attached.
    pub fn prepare_launch_slot(&mut self, cx: &mut Context<Self>) -> Option<(Id, Option<Id>)> {
        let p = self.project_mut()?;
        if p.loading {
            p.loading = false;
        }
        let gid = p.layout.active_group;
        let launcher = p.layout.groups.get(&gid).and_then(|g| {
            g.tabs.iter().copied().find(|t| {
                matches!(p.content.get(t), Some(Content::Launcher)) && !p.preparing.has_tab(*t)
            })
        });
        cx.notify();
        Some((gid, launcher))
    }

    /// Whether the shown project is still restoring its saved tabs.
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn loading(&self) -> bool {
        self.project().is_none_or(|p| p.loading)
    }

    /// The shown project's active group.
    #[cfg(feature = "dev-capture")]
    pub fn active_group(&self) -> Id {
        self.project().map_or(0, |p| p.layout.active_group)
    }

    /// Whether `tab` of `root` still shows a launcher (a creation that
    /// finishes later only replaces the launcher it started from).
    pub fn is_launcher(&self, root: &std::path::Path, tab: Id) -> bool {
        let owner_matches = if self.is_showing_global() {
            self.tab_root(tab).map(PathBuf::as_path) == Some(root)
        } else {
            self.root.as_deref() == Some(root)
        };
        owner_matches
            && matches!(
                self.project().and_then(|p| p.content.get(&tab)),
                Some(Content::Launcher)
            )
    }

    /// The group showing `tab`.
    pub fn group_of(&self, tab: Id) -> Option<Id> {
        self.project()?
            .layout
            .groups
            .iter()
            .find(|(_, g)| g.tabs.contains(&tab))
            .map(|(group, _)| *group)
    }

    /// A new launcher tab in `group` (`createLauncher`).
    pub fn new_launcher_tab(&mut self, group: Id, cx: &mut Context<Self>) -> Option<Id> {
        let target_root = self
            .is_showing_global()
            .then(|| self.root().cloned())
            .flatten();
        let p = self.project_mut()?;
        // Explicit work takes precedence over an older asynchronous restore.
        p.loading = false;
        p.ensure_tab_on_load = false;
        let id = p.layout.add(group);
        p.content.insert(id, Content::Launcher);
        if let Some(root) = target_root {
            p.tab_roots.insert(id, root);
        }
        cx.notify();
        Some(id)
    }

    /// Ensures the active project has at least one tab (a fresh `New tab`
    /// launcher) when the right sidebar opens on an empty workbench, keeping
    /// the "1 tab = 1 page" invariant. If saved state is still loading, defers
    /// creation until restore finishes so persisted tabs are never overwritten.
    pub fn ensure_open_tab(&mut self, cx: &mut Context<Self>) {
        if self.pending_card.is_some() {
            return;
        }
        // A global tab's new chat works in the home folder until the user
        // picks one; the project shown never chooses it.
        let target_root = self
            .is_showing_global()
            .then(crate::platform::paths::home_dir);
        let Some(p) = self.project_mut() else {
            return;
        };
        if p.loading {
            p.ensure_tab_on_load = true;
            return;
        }
        p.ensure_tab_on_load = false;
        if p.layout.groups.values().all(|g| g.tabs.is_empty()) {
            let group = p.layout.active_group;
            let id = p.layout.add(group);
            p.content.insert(id, Content::Launcher);
            if let Some(root) = target_root {
                p.tab_roots.insert(id, root);
            }
            cx.notify();
        }
    }

    /// `item` fills the launcher `tab` (or a new tab of `group`), which
    /// becomes active.
    pub fn place(
        &mut self,
        group: Id,
        tab: Option<Id>,
        item: Rc<dyn AgentBenchItem>,
        cx: &mut Context<Self>,
    ) -> Option<Id> {
        let target_root = tab
            .and_then(|t| self.tab_root(t).cloned())
            .or_else(|| self.root().cloned())?;
        if !self.can_create_for(&target_root, item.kind()) {
            return None;
        }
        if let Some(tab) = tab
            && !self.launcher_available(&target_root, tab)
        {
            return None;
        }
        let is_global = self.is_showing_global();
        let content = self.content(item, cx);
        let p = self.project_mut()?;
        let id = tab.unwrap_or_else(|| p.layout.add(group));
        p.content.insert(id, content);
        if is_global {
            p.tab_roots.entry(id).or_insert(target_root);
        }
        // Replacing a launcher keeps its visual key, group and current selection.
        if tab.is_none() {
            p.layout.activate(group, id);
        }
        cx.notify();
        Some(id)
    }

    /// `recordCreationFailure`: `tab` could not be created, for `message`;
    /// `retry`, when the failure may pass, tries again.
    pub fn fail_creation(
        &mut self,
        tab: Id,
        message: String,
        retry: Option<CreationRetry>,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root.clone() else {
            return;
        };
        self.creation_failure = Some(CreationFailure {
            root,
            tab,
            message,
            retry,
        });
        cx.notify();
    }

    /// The reported failure, if it belongs to the shown project.
    pub(super) fn shown_failure(&self) -> Option<&CreationFailure> {
        self.creation_failure
            .as_ref()
            .filter(|f| self.root.as_ref() == Some(&f.root))
    }

    /// A saved tab of `item` in the shown project (tests).
    #[cfg(test)]
    pub fn lab_retained(&mut self, item: RetainedItem, cx: &mut Context<Self>) {
        if let Some(p) = self.project_mut() {
            p.loading = false;
            let id = p.layout.add(0);
            p.content.insert(id, Content::Retained(item));
        }
        cx.notify();
    }

    /// The shown project's tab count (tests).
    #[cfg(test)]
    pub fn tab_count(&self) -> usize {
        self.project().map_or(0, |p| p.content.len())
    }

    /// The shown project's active tab in its active group (tests and visual captures).
    #[cfg(any(test, feature = "dev-capture"))]
    pub fn active_tab(&self) -> Option<Id> {
        let p = self.project()?;
        p.layout.groups.get(&p.layout.active_group)?.active
    }

    /// Closes `id` through the normal non-forced close path (tests).
    #[cfg(test)]
    pub fn close_for_test(&mut self, id: Id, cx: &mut Context<Self>) {
        self.close(id, false, cx);
    }

    /// The tab whose creation failure is reported.
    #[cfg(test)]
    pub fn creation_failure_tab(&self) -> Option<Id> {
        self.shown_failure().map(|f| f.tab)
    }

    /// A new creation in the shown project replaces its reported failure;
    /// another project's stays with it.
    pub fn clear_creation_failure(&mut self, cx: &mut Context<Self>) {
        if self.shown_failure().is_some() {
            self.creation_failure = None;
            cx.notify();
        }
    }

    /// The resources the shown project's `kind` items have open
    /// (`excludedHistoryResourceIds`).
    pub fn open_resources(&self, kind: ItemKind, cx: &App) -> Vec<String> {
        self.root
            .as_deref()
            .map(|root| self.open_resources_for(root, kind, cx))
            .unwrap_or_default()
    }

    /// The resources `root`'s `kind` items have open
    /// (`excludedHistoryResourceIds`).
    pub fn open_resources_for(
        &self,
        root: &std::path::Path,
        kind: ItemKind,
        cx: &App,
    ) -> Vec<String> {
        let global_key = global_tab_store_key();
        if self.global_tabs
            && let Some(p) = self.projects.get(&global_key)
            && !self.projects.contains_key(root)
        {
            return p
                .content
                .iter()
                .filter(|(tab_id, _)| {
                    p.tab_roots
                        .get(tab_id)
                        .or(self.default_root.as_ref())
                        .map(PathBuf::as_path)
                        == Some(root)
                })
                .filter_map(|(_, c)| c.item())
                .filter(|item| item.kind() == kind)
                .filter_map(|item| item.snapshot(cx).resource_id)
                .collect();
        }
        self.projects
            .get(root)
            .map(|p| {
                p.content
                    .values()
                    .filter_map(Content::item)
                    .filter(|item| item.kind() == kind)
                    .filter_map(|item| item.snapshot(cx).resource_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// View of the active tab in the active group if it has `kind`.
    pub fn active_item_view(&self, kind: ItemKind) -> Option<AnyView> {
        let p = self.project()?;
        let tab = p.layout.groups.get(&p.layout.active_group)?.active?;
        let item = p.content.get(&tab)?.item()?;
        (item.kind() == kind).then(|| item.view())
    }

    /// Activates or reopens an existing `kind` tab in the shown project, or
    /// returns the `(group, launcher_tab)` slot where the host can place a new
    /// item.
    pub fn ensure_item_view(
        &mut self,
        kind: ItemKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<AnyView>, Option<(Id, Option<Id>)>) {
        if self.root.is_none() {
            return (None, None);
        }
        if let Some(p) = self.project_mut()
            && p.loading
        {
            p.loading = false;
        }
        if let Some(view) = self.active_item_view(kind) {
            return (Some(view), None);
        }
        let found_live = self.project().and_then(|p| {
            for (&gid, g) in &p.layout.groups {
                for &tid in &g.tabs {
                    if let Some(Content::Item { item, .. }) = p.content.get(&tid)
                        && item.kind() == kind
                    {
                        return Some((gid, tid));
                    }
                }
            }
            None
        });
        if let Some((gid, tid)) = found_live {
            if let Some(p) = self.project_mut() {
                p.layout.activate(gid, tid);
            }
            cx.notify();
            return (
                self.project()
                    .and_then(|p| p.content.get(&tid))
                    .and_then(Content::item)
                    .map(|item| item.view()),
                None,
            );
        }
        let found_retained = self.project().and_then(|p| {
            for (&gid, g) in &p.layout.groups {
                for &tid in &g.tabs {
                    if let Some(Content::Retained(item)) = p.content.get(&tid)
                        && item.kind() == Some(kind)
                    {
                        return Some((gid, tid, item.clone()));
                    }
                }
            }
            None
        });
        if let Some((gid, tid, retained)) = found_retained {
            self.reopen(gid, tid, retained, window, cx);
            if let Some(view) = self
                .project()
                .and_then(|p| p.content.get(&tid))
                .and_then(Content::item)
                .map(|item| item.view())
            {
                return (Some(view), None);
            }
        }
        let slot = self.project().map(|p| {
            let gid = p.layout.active_group;
            let launcher = p.layout.groups.get(&gid).and_then(|g| {
                g.tabs.iter().copied().find(|t| {
                    matches!(p.content.get(t), Some(Content::Launcher)) && !p.preparing.has_tab(*t)
                })
            });
            (gid, launcher)
        });
        (None, slot)
    }

    pub(super) fn attach(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if !self.projects.contains_key(&root) {
            self.projects.insert(
                root.clone(),
                Project {
                    loading: true,
                    ..Default::default()
                },
            );
            ui_state_store::load(root.clone(), self.store_tx.clone(), self.wake.clone());
        }
        if self.root.as_ref() != Some(&root) {
            self.context_menu = None;
        }
        self.root = Some(root);
        self.confirm = None;
        self.bounds.clear();
        self.overflow = None;
        cx.notify();
    }

    pub(super) fn restore_results(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        while let Ok(event) = self.store_rx.try_recv() {
            match event {
                ResultEvent::Loaded(root, result) => {
                    if let Some(project) = self.projects.get_mut(&root)
                        && project.loading
                    {
                        project.loading = false;
                        changed = true;
                        match result {
                            Ok(Some(saved)) => match StoredProject::read(saved) {
                                Some(stored) => {
                                    project.layout = stored.layout;
                                    project.content = stored
                                        .items
                                        .into_iter()
                                        .map(|(id, item)| {
                                            (
                                                id,
                                                if matches!(item, RetainedItem::Launcher) {
                                                    Content::Launcher
                                                } else {
                                                    Content::Retained(item)
                                                },
                                            )
                                        })
                                        .collect();
                                }
                                _ => {
                                    project.storage_error = Some(
                                        crate::localization::t("native.workbench.invalidState")
                                            .into(),
                                    )
                                }
                            },
                            Ok(None) => {}
                            Err(e) => project.storage_error = Some(e),
                        }
                        if std::mem::take(&mut project.ensure_tab_on_load)
                            && self.root.as_deref() == Some(root.as_path())
                            && self.content_visible
                            && project.layout.groups.values().all(|g| g.tabs.is_empty())
                        {
                            let group = project.layout.active_group;
                            let id = project.layout.add(group);
                            project.content.insert(id, Content::Launcher);
                        }
                    }
                }
                ResultEvent::Saved(root, result) => {
                    if let Some(project) = self.projects.get_mut(&root)
                        && let Err(e) = result
                    {
                        project.storage_error = Some(e);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            cx.notify();
        }
    }

    pub(super) fn persist(&mut self, cx: &App) {
        let global_key = global_tab_store_key();
        for (root, project) in &mut self.projects {
            if project.loading || root == &global_key {
                continue;
            }
            let items = project
                .content
                .iter()
                .map(|(id, content)| {
                    (
                        *id,
                        match content {
                            Content::Launcher => RetainedItem::Launcher,
                            Content::Retained(item) => item.clone(),
                            Content::Item { item, .. } => item.retained(cx),
                        },
                    )
                })
                .collect();
            let stored = StoredProject {
                version: 1,
                layout: project.layout.clone(),
                items,
            };
            if let Some(value) = stored.to_saved() {
                let hash = blake3::hash(value.to_string().as_bytes());
                if project.saved != Some(hash)
                    && ui_state_store::save(
                        root.clone(),
                        value,
                        self.store_tx.clone(),
                        self.wake.clone(),
                    )
                {
                    project.saved = Some(hash);
                }
            }
        }
    }

    /// "Reconnect" on a saved tab: the host's contribution reopens it.
    pub(super) fn reopen(
        &mut self,
        group: Id,
        tab: Id,
        item: RetainedItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(host)) = (self.tab_root(tab).cloned(), self.host.clone()) else {
            return;
        };
        let content = match item {
            RetainedItem::Launcher => Content::Launcher,
            item => match host.reopen(&root, tab, &item, window, cx) {
                Ok(item) => self.content(item, cx),
                Err(error) => {
                    if let Some(p) = self.project_mut() {
                        p.storage_error = Some(error);
                    }
                    cx.notify();
                    return;
                }
            },
        };
        if let Some(p) = self.project_mut() {
            p.content.insert(tab, content);
            p.layout.activate(group, tab);
        }
        cx.notify();
    }

    pub fn has_running(&self, cx: &App) -> bool {
        self.projects
            .values()
            .any(|p| p.content.values().any(|c| c.busy(cx)))
    }

    pub fn shutdown(&mut self, cx: &mut Context<Self>) {
        self.persist(cx);
        self.projects.clear();
        if let Some(host) = self.host.clone() {
            host.shutdown(cx);
        }
        self.root = None;
        self.context_menu = None;
        self.default_root = None;
        self.last_active_project = None;
        cx.notify();
    }

    pub(super) fn item_count_for(
        &self,
        project: &Project,
        root: &std::path::Path,
        kind: ItemKind,
    ) -> usize {
        if self.is_showing_global() {
            project
                .content
                .iter()
                .filter(|(tab_id, content)| {
                    content.kind() == Some(kind)
                        && project
                            .tab_roots
                            .get(tab_id)
                            .or(self.default_root.as_ref())
                            .map(PathBuf::as_path)
                            == Some(root)
                })
                .count()
        } else {
            project
                .content
                .values()
                .filter(|c| c.kind() == Some(kind))
                .count()
        }
    }

    /// `ProjectWorkbenchStore.canCreate`: a contribution's `maximumItems`.
    pub fn can_create(&self, kind: ItemKind) -> bool {
        if let Some(root) = self.root() {
            return self.can_create_for(root, kind);
        }
        false
    }

    /// Per-project admission limit for `kind` in `root`.
    pub fn can_create_for(&self, root: &std::path::Path, kind: ItemKind) -> bool {
        self.project().is_some_and(|p| {
            let preparing = if self.is_showing_global() {
                p.preparing.has_kind_for(root, kind)
            } else {
                p.preparing.has_kind(kind)
            };
            !preparing && self.item_count_for(p, root, kind) < kind.maximum_items()
        })
    }

    /// Focus within `group`'s content (`activate-group`): it becomes the
    /// active group, so its shown item is the command target.
    pub(super) fn activate_group(&mut self, group: Id, cx: &mut Context<Self>) {
        if let Some(p) = self.project_mut()
            && p.layout.active_group != group
            && p.layout.groups.contains_key(&group)
        {
            p.layout.active_group = group;
            cx.notify();
        }
    }

    pub(super) fn add(&mut self, group: Id, cx: &mut Context<Self>) {
        let target_root = self
            .is_showing_global()
            .then(|| self.root().cloned())
            .flatten();
        if let Some(p) = self.project_mut() {
            let id = p.layout.add(group);
            p.content.insert(id, Content::Launcher);
            if let Some(root) = target_root {
                p.tab_roots.insert(id, root);
            }
            p.layout.active_group = group;
        }
        cx.notify();
    }

    /// `close.decide`, then `close.commit`: a busy item asks first, a
    /// blocked one only keeps its tab.
    pub(super) fn close(&mut self, id: Id, force: bool, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let key = (root.clone(), id);
        // A close already committed waits for its release: asking again
        // commits nothing more.
        if (force && self.confirm == Some(id) && self.close_reason == CloseDecision::Blocked)
            || self.closing.contains(&key)
        {
            return;
        }
        let item = self
            .project()
            .and_then(|p| p.content.get(&id))
            .and_then(|c| match c {
                Content::Item { item, .. } => Some(item.clone()),
                _ => None,
            });
        let Some(item) = item else {
            self.remove_tab(&root, id, cx);
            return;
        };
        match item.close_decision(cx) {
            CloseDecision::Blocked => {
                self.request_close_confirmation(id, cx);
                return;
            }
            CloseDecision::Confirm if !force => {
                self.request_close_confirmation(id, cx);
                return;
            }
            _ => {}
        }
        let Some(release) = item.commit_close() else {
            self.remove_tab(&root, id, cx);
            return;
        };
        self.confirm = None;
        self.closing.insert(key.clone());
        // The tab closes once its item is released; a refusal presents the
        // latest decision again.
        cx.spawn(async move |this, cx| {
            let released = release.await;
            this.update(cx, |s, cx| {
                s.closing.remove(&key);
                if released {
                    s.remove_tab(&root, id, cx);
                } else if s.root.as_ref() == Some(&root)
                    && s.project()
                        .and_then(|p| p.content.get(&id))
                        .is_some_and(|c| c.busy(cx))
                {
                    s.request_close_confirmation(id, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// `removeItem`: the tab leaves `root`'s layout. Collapses any secondary
    /// split group emptied by the close, and emits [`AgentBenchEvent::ClosedLastTab`]
    /// when the active project has no tabs left.
    pub(super) fn remove_tab(&mut self, root: &std::path::Path, id: Id, cx: &mut Context<Self>) {
        let mut closed_last = false;
        let global = root == global_tab_store_key();
        if let Some(p) = self.projects.get_mut(root) {
            let group = p
                .layout
                .groups
                .iter()
                .find(|(_, g)| g.tabs.contains(&id))
                .map(|(gid, _)| *gid);
            p.layout.remove(id);
            p.content.remove(&id);
            p.tab_roots.remove(&id);
            p.preparing.remove(id);
            if let Some(gid) = group {
                p.layout.remove_empty_group(gid);
            }
            p.ensure_tab_on_load = false;
            closed_last = self.root.as_deref() == Some(root)
                && p.layout.groups.values().all(|g| g.tabs.is_empty());
        }
        if let Some(host) = self.host.clone() {
            cx.defer(move |cx| host.tab_removed(id, cx));
        }
        // A failure reported for a closed tab has nothing left to retry.
        if self
            .creation_failure
            .as_ref()
            .is_some_and(|f| f.tab == id && f.root == root)
        {
            self.creation_failure = None;
        }
        if self.root.as_deref() == Some(root) {
            if matches!(self.context_menu, Some(super::menus::ContextMenu::Tab { tab, .. }) if tab == id)
            {
                self.context_menu = None;
            }
            if self.confirm == Some(id) {
                self.confirm = None;
            }
        }
        if global {
            cx.emit(AgentBenchEvent::GlobalTabClosed(id));
        }
        if closed_last && !self.suppress_closed_last {
            cx.emit(AgentBenchEvent::ClosedLastTab);
        }
        cx.notify();
    }

    pub(super) fn split(
        &mut self,
        group: Id,
        axis: Axis,
        tab: Option<Id>,
        after: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(p) = self.project_mut() {
            p.layout.split(group, axis, after, tab);
        }
        cx.notify();
    }
}
