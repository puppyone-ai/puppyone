//! Server projections. Keep layout IDs, folds, drafts and tab bindings on this client.
use super::*;
use po_contracts::agent::contract::chat_directory::{
    ChatProject, ProjectDirectory, ProjectEdit, ProjectKind,
};

#[derive(Default)]
pub(in crate::app) struct ProjectView {
    pub folder: Option<String>,
    pub groups: Vec<ChatProject>,
    /// Session ID -> (display group, stable position in the Server snapshot).
    pub rows: HashMap<String, (String, usize)>,
    pub(super) wake: Option<async_channel::Sender<()>>,
    pub(super) pending: Vec<ProjectEdit>,
    /// Only user-initiated changes since the last snapshot; never replay saved layout as edits.
    assignments: HashMap<String, Option<String>>,
    names: HashMap<String, String>,
}

// Space IDs were historically window-global. Scope imported IDs to the device
// so two computers cannot overwrite one another's layout or fold state.
fn prefix(machine: &Machine) -> String {
    machine
        .remote_id()
        .map(|id| format!("host:{id}:"))
        .unwrap_or_default()
}

impl ProjectView {
    /// Forget the projection and pending edits, not the active reader's address.
    pub(super) fn clear_snapshot(&mut self) {
        *self = Self {
            folder: self.folder.take(),
            wake: self.wake.take(),
            ..Self::default()
        };
    }

    fn assignments(&self, machine: &Machine, library: &Library) -> HashMap<String, Option<String>> {
        let prefix = prefix(machine);
        let mut result = HashMap::new();
        for card in library.cards.iter().filter(|c| &c.machine == machine) {
            for pane in &card.sessions {
                if pane.remote_folder != self.folder {
                    continue;
                }
                if let Some(thread) = pane.thread_id() {
                    result.insert(
                        thread.to_owned(),
                        card.space
                            .as_deref()
                            .and_then(|s| s.strip_prefix(&prefix))
                            .map(str::to_owned),
                    );
                }
            }
        }
        result
    }

    fn names(machine: &Machine, library: &Library) -> HashMap<String, String> {
        let prefix = prefix(machine);
        library
            .session_groups_of(machine)
            .filter_map(|g| Some((g.id.strip_prefix(&prefix)?.to_owned(), g.name.clone())))
            .collect()
    }

    pub(super) fn capture(&mut self, machine: &Machine, library: &Library) {
        if self.groups.is_empty() || self.wake.is_none() {
            return;
        }
        let names = Self::names(machine, library);
        let assignments = self.assignments(machine, library);
        for (id, name) in &names {
            match self.names.get(id) {
                None => self.pending.push(ProjectEdit::Create {
                    id: id.clone(),
                    name: name.clone(),
                }),
                Some(old) if name != old => self.pending.push(ProjectEdit::Rename {
                    id: id.clone(),
                    name: name.clone(),
                }),
                _ => {}
            }
        }
        for (session, project) in &assignments {
            // Remove already unfiles the entire group atomically, even a group
            // larger than a command batch. Never fan it out into N assignments.
            let unfile = self
                .assignments
                .get(session)
                .and_then(Option::as_ref)
                .is_some_and(|old| names.contains_key(old));
            if self.assignments.get(session) != Some(project) && (project.is_some() || unfile) {
                self.pending.push(ProjectEdit::Assign {
                    session: session.clone(),
                    project: project.clone(),
                });
            }
        }
        for id in self.names.keys().filter(|id| !names.contains_key(*id)) {
            self.pending.push(ProjectEdit::Remove { id: id.clone() });
        }
        self.assignments = assignments;
        self.names = names;
        if !self.pending.is_empty()
            && let Some(wake) = &self.wake
        {
            let _ = wake.try_send(());
        }
    }

    pub(super) fn install(
        &mut self,
        machine: &Machine,
        library: &mut Library,
        snapshot: ProjectDirectory,
    ) {
        // Never paint an older snapshot over a user action waiting to be sent.
        if !self.pending.is_empty() {
            return;
        }
        let prefix = prefix(machine);
        let spaces: HashSet<_> = snapshot
            .projects
            .iter()
            .filter(|g| g.kind == ProjectKind::Custom)
            .map(|g| g.id.as_str())
            .collect();
        let mut folded = HashMap::new();
        library.spaces.retain(|group| {
            if &group.machine == machine && group.id.starts_with(&prefix) {
                folded.insert(group.id.clone(), group.folded);
                false
            } else {
                true
            }
        });
        for group in snapshot
            .projects
            .iter()
            .filter(|g| g.kind == ProjectKind::Custom)
        {
            let id = format!("{prefix}{}", group.id);
            library.spaces.push(SessionGroup {
                folded: folded.get(&id).copied().unwrap_or(false),
                id,
                name: group.name.clone(),
                machine: machine.clone(),
            });
        }
        self.rows = snapshot
            .sessions
            .into_iter()
            .enumerate()
            .filter_map(|(i, s)| Some((s.id, (s.project_id?, i))))
            .collect();
        for card in library.cards.iter_mut().filter(|c| &c.machine == machine) {
            let mut targets = card
                .sessions
                .iter()
                .filter(|s| s.remote_folder == self.folder)
                .filter_map(|s| self.rows.get(s.thread_id()?))
                .map(|(group, _)| {
                    spaces
                        .contains(group.as_str())
                        .then(|| format!("{prefix}{group}"))
                });
            if let Some(first) = targets.next() {
                card.space = if targets.all(|other| other == first) {
                    first
                } else {
                    None
                };
            } else if card.space.as_deref().is_some_and(|s| {
                s.strip_prefix(&prefix)
                    .is_some_and(|id| !spaces.contains(id))
            }) {
                card.space = None;
            }
        }
        self.groups = snapshot.projects;
        self.assignments = self.assignments(machine, library);
        self.names = Self::names(machine, library);
    }
}

impl Sessions {
    /// A complete Server snapshot supersedes a sleeping, cached remote card.
    /// Never destroy the local layout on an omission: it could be a revoked
    /// root, an archived chat, or a legacy catalog that is not available yet.
    pub(in crate::app) fn pending_remote_card(&self, card: &Card) -> bool {
        card.is_remote_placeholder()
            || card
                .sessions
                .iter()
                .any(|p| p.thread_id().is_none() || self.live.contains_key(&p.id))
    }

    pub(in crate::app) fn project_view(&self, machine: &Machine) -> Option<&ProjectView> {
        self.projects.get(machine).filter(|p| !p.groups.is_empty())
    }
}
