//! A project is presentation metadata, never an authority to execute in a directory.
use super::*;
use crate::agent::application::ports::ChatRecords;
use crate::agent::contract::chat_directory::{
    ChatKey, ChatProject, ProjectDirectory, ProjectEdit, ProjectKind,
};
use crate::agent::storage::chat_projects::ProjectData;
use crate::agent::storage::chat_record_store::ChatRecordStore;
use crate::platform::paths::{canonical_user_path, home_dir};
use po_server_runtime::relay::runtime;
use std::path::Path;

pub(super) enum DirectoryAccess {
    Disabled,
    Folder,
    Personal(PersonalDirectory),
}

pub(super) struct PersonalDirectory {
    pub(super) store: ChatRecordStore,
    home: PathBuf,
}

fn unavailable() -> SessionPortError {
    SessionPortError::unavailable("The Server could not read the chat directory.")
}
fn denied() -> SessionPortError {
    SessionPortError::permission_denied("The chat folder is not available.")
}
fn stale() -> SessionPortError {
    SessionPortError::conflict("The project directory changed. Refresh to try again.")
}

/// Inspect the stored path, not a path supplied by the client. Refuse aliases
/// that have been redirected since recording, including in-tree symlinks.
fn within_home(root: &Path, home: &Path) -> bool {
    root.is_absolute()
        && root.strip_prefix(home).is_ok_and(|relative| {
            relative.components().all(|component| {
                matches!(component, std::path::Component::Normal(name) if !name.eq_ignore_ascii_case(std::ffi::OsStr::new(".git")))
            })
        })
        && root.is_dir()
        && canonical_user_path(root).is_ok_and(|canonical| canonical == root)
}

impl AgentSessionService {
    pub(crate) fn with_personal_directory(mut self, store: Option<ChatRecordStore>) -> Self {
        if self.paired
            && let Some(store) = store
            && let Ok(home) = canonical_user_path(&home_dir())
        {
            self.directory = DirectoryAccess::Personal(PersonalDirectory { store, home });
        }
        self
    }

    #[cfg(test)]
    pub(crate) fn with_fixture_directory(mut self, store: ChatRecordStore, home: PathBuf) -> Self {
        assert!(self.paired);
        self.directory = DirectoryAccess::Personal(PersonalDirectory { store, home });
        self
    }

    pub(super) fn chat_computer(
        &self,
        scope: &str,
        session: &str,
        edit: crate::agent::storage::chat_record_store::ComputerEdit,
    ) -> Result<Vec<crate::agent::contract::session_port::ChatComputer>, SessionPortError> {
        if !self.machine_kind.accepts_client_lease(false) || !self.paired {
            return Err(SessionPortError::permission_denied("Local IPC required."));
        }
        if session.trim().is_empty() {
            return Err(SessionPortError::invalid_input("Invalid chat ID."));
        }
        let dir = self.project_store(None)?;
        runtime()
            .block_on(
                dir.store
                    .chat_computer(scope.to_owned(), session.to_owned(), edit),
            )
            .map_err(|_| SessionPortError::unavailable("Unable to confirm this chat's computer."))
    }

    pub(super) fn project_store(
        &self,
        grant: Option<&Path>,
    ) -> Result<&PersonalDirectory, SessionPortError> {
        let DirectoryAccess::Personal(directory) = &self.directory else {
            return Err(if self.paired {
                unavailable()
            } else {
                SessionPortError::unsupported("No personal project directory.")
            });
        };
        // Only the authenticated personal home represents the computer. An
        // explicit folder grant keeps its existing exact-root list and controls.
        if self.machine_kind == MachineKind::RemoteComputer
            && grant != Some(directory.home.as_path())
        {
            return Err(denied());
        }
        Ok(directory)
    }

    pub(super) fn resolve_saved_root(
        &self,
        grant: Option<PathBuf>,
        session: &str,
    ) -> Result<Option<PathBuf>, SessionPortError> {
        if self.machine_kind != MachineKind::RemoteComputer {
            return Ok(grant);
        }
        let Ok(dir) = self.project_store(grant.as_deref()) else {
            return Ok(grant);
        };
        let saved = runtime()
            .block_on(dir.store.get_session(session.to_owned(), None))
            .map_err(|_| unavailable())?;
        let root = if let Some(saved) = saved {
            PathBuf::from(saved.workspace_root)
        } else {
            // Pre-record chats may only exist in the native catalog. A layout
            // entry is a hint, not evidence: confirm the exact id in that root.
            let data = runtime()
                .block_on(dir.store.projects(None, vec![]))
                .map_err(|_| unavailable())?
                .ok_or_else(stale)?;
            let mut candidates = data.rows.iter().filter(|row| row.key.1 == session);
            let Some(candidate) = candidates.next() else {
                return Ok(grant);
            };
            let path = PathBuf::from(&candidate.key.0);
            if candidates.next().is_some() || !within_home(&path, &dir.home) {
                return Err(denied());
            }
            if path != dir.home && !self.catalog_at(&path)?.contains_key(session) {
                return Err(denied());
            }
            path
        };
        if !within_home(&root, &dir.home) {
            return Err(denied());
        }
        Ok(Some(root))
    }

    fn catalog_at(&self, root: &Path) -> Result<HashMap<String, SessionSummary>, SessionPortError> {
        let scope = Self::owner_scope(Some(root))?;
        Ok(self
            .executor
            .list_sessions_with_options(&scope, Some(root), 0, false)?
            .unwrap_or_default()
            .into_iter()
            .filter(|s| !s.archived)
            .map(|s| (s.id.clone(), s))
            .collect())
    }

    fn hydrate_legacy(
        &self,
        mut data: ProjectData,
        dir: &PersonalDirectory,
        remote: bool,
    ) -> Result<ProjectData, SessionPortError> {
        // One read per distinct root with pre-SQLite chats only. Do not ask
        // for native discovery, walk the disk or open any Agent conversation.
        let mut catalogs = HashMap::new();
        for row in data.rows.iter_mut().filter(|r| r.provider.is_none()) {
            let root = Path::new(&row.key.0);
            if !root.is_absolute() || !root.is_dir() || (remote && !within_home(root, &dir.home)) {
                continue;
            }
            let entries = match catalogs.entry(root) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => e.insert(self.catalog_at(root)?),
            };
            if let Some(item) = entries.remove(&row.key.1) {
                row.title = item.title;
                row.provider = item.provider_id;
                row.updated = item.updated_at;
            }
        }
        Ok(data)
    }

    pub(super) fn local_directory(
        &self,
        edits: Vec<(ChatKey, bool)>,
        after: i64,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        if self.machine_kind != MachineKind::Local {
            return Err(denied());
        }
        let dir = self.project_store(None)?;
        let changes = runtime()
            .block_on(dir.store.sync_directory(edits, after))
            .map_err(|_| unavailable())?;
        Ok(AgentSessionResponse::LocalDirectory { changes })
    }

    /// Exact-root history is also the source for a single-folder directory.
    /// v1 archive/identity queries keep their own limit and archived filter.
    pub(super) fn workspace_sessions(
        &self,
        scope: &str,
        root: Option<&Path>,
        limit: usize,
        include_archived: bool,
    ) -> Result<Vec<SessionSummary>, SessionPortError> {
        let mut merged = self
            .folders
            .lock()
            .unwrap()
            .get(scope)
            .map(|store| store.sessions.clone())
            .unwrap_or_default();
        if let Some(sessions) =
            self.executor
                .list_sessions_with_options(scope, root, limit, include_archived)?
        {
            for session in sessions {
                merged
                    .entry(session.id.clone())
                    .and_modify(|existing| {
                        existing.history_only = session.history_only;
                        // Receipts track activity. Only the recorded session
                        // supplies the name, even when the receipt is newer.
                        if session
                            .title
                            .as_deref()
                            .is_some_and(|t| !t.trim().is_empty())
                        {
                            existing.title = session.title.clone();
                        }
                        if session.provider_id.is_some() {
                            existing.provider_id = session.provider_id.clone();
                        }
                        if session.updated_at >= existing.updated_at {
                            existing.archived = session.archived;
                            existing.updated_at = session.updated_at.clone();
                        }
                    })
                    .or_insert(session);
            }
        }
        let mut sessions: Vec<_> = merged
            .into_values()
            .filter(|s| include_archived || !s.archived)
            .collect();
        sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        if limit > 0 {
            sessions.truncate(limit);
        }
        Ok(sessions)
    }

    pub(super) fn project_page(
        &self,
        channel_folder: &str,
        grant: Option<&Path>,
        edits: Vec<ProjectEdit>,
        offset: usize,
        revision: String,
    ) -> Result<AgentSessionResponse, SessionPortError> {
        if edits.len() > 256 || (!edits.is_empty() && offset != 0) {
            return Err(stale());
        }
        // Only the Server can select the scope. An exact grant never reads the
        // computer's projects, their names, clocks, or any sibling's catalog.
        if self.machine_kind == MachineKind::RemoteComputer {
            let root = grant.ok_or_else(denied)?;
            let scope = match &self.directory {
                DirectoryAccess::Folder => {
                    if po_server_runtime::agent_session::is_home_directory(root) {
                        return Err(denied());
                    }
                    // Same principal as the guest's history, not an owner scope.
                    Some(channel_folder.to_owned())
                }
                DirectoryAccess::Personal(dir) if root != dir.home => {
                    Some(Self::owner_scope(Some(root))?)
                }
                _ => None,
            };
            if let Some(scope) = scope {
                if !edits.is_empty()
                    || !root.is_dir()
                    || !canonical_user_path(root).is_ok_and(|p| p == root)
                {
                    return Err(denied());
                }
                let mut sessions = self.workspace_sessions(&scope, Some(root), 0, false)?;
                for session in &mut sessions {
                    session.owner_name = None;
                    session.owner_user_id = None;
                }
                return paginate(ProjectDirectory::single_folder(sessions), offset, revision);
            }
        }
        let dir = self.project_store(grant)?;
        let remote = self.machine_kind == MachineKind::RemoteComputer;
        let read = |expected, batch| {
            let data = runtime()
                .block_on(dir.store.projects(expected, batch))
                .map_err(|_| unavailable())?
                .ok_or_else(stale)?;
            self.hydrate_legacy(data, dir, remote)
        };
        let data = read(None, vec![])?;
        let clock = data.revision;
        let mut page = project(data, &dir.home, remote);
        if !edits.is_empty() {
            authorize(&page, &edits)?;
            page = project(read(Some(clock), edits)?, &dir.home, remote);
        }
        paginate(page, offset, revision)
    }
}

fn paginate(
    mut page: ProjectDirectory,
    offset: usize,
    revision: String,
) -> Result<AgentSessionResponse, SessionPortError> {
    // The identity covers ordering and project labels on every page.
    page.revision = blake3::hash(&serde_json::to_vec(&page).map_err(|_| unavailable())?)
        .to_hex()
        .to_string();
    if offset != 0 && (offset >= page.sessions.len() || page.revision != revision) {
        return Err(stale());
    }
    let end = (offset + 100).min(page.sessions.len());
    let next = if end == page.sessions.len() { 0 } else { end };
    page.sessions = page.sessions.drain(offset..end).collect();
    if offset != 0 {
        page.projects.clear();
    }
    Ok(AgentSessionResponse::Projects {
        directory: page,
        next,
    })
}

fn authorize(page: &ProjectDirectory, edits: &[ProjectEdit]) -> Result<(), SessionPortError> {
    let mut groups: HashSet<_> = page
        .projects
        .iter()
        .filter(|p| p.kind == ProjectKind::Custom)
        .map(|p| p.id.as_str())
        .collect();
    let visible: HashSet<_> = page
        .sessions
        .iter()
        .filter(|s| !s.history_only)
        .map(|s| s.id.as_str())
        .collect();
    for edit in edits {
        let valid = match edit {
            ProjectEdit::Create { id, name } => {
                uuid::Uuid::parse_str(id).is_ok() && valid_name(name) && groups.insert(id)
            }
            ProjectEdit::Rename { id, name } => groups.contains(id.as_str()) && valid_name(name),
            ProjectEdit::Remove { id } => groups.remove(id.as_str()),
            ProjectEdit::Assign { session, project } => {
                visible.contains(session.as_str())
                    && project
                        .as_ref()
                        .is_none_or(|id| groups.contains(id.as_str()))
            }
        };
        if !valid {
            return Err(stale());
        }
    }
    Ok(())
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 512 && !name.chars().any(char::is_control)
}

fn project(data: ProjectData, home: &Path, remote: bool) -> ProjectDirectory {
    let mut allowed = HashMap::new();
    let mut hidden = HashSet::new();
    for row in &data.rows {
        let visible = *allowed
            .entry(row.key.0.as_str())
            .or_insert_with(|| !remote || within_home(Path::new(&row.key.0), home));
        if !visible && let Some(id) = &row.group {
            hidden.insert(id.as_str());
        }
    }
    // A group spanning an inaccessible root cannot be renamed or removed
    // remotely. Its accessible chats still appear under their natural project.
    let mut groups = HashMap::new();
    let mut order = Vec::new();
    for (id, name) in data.groups {
        if hidden.contains(id.as_str()) {
            continue;
        }
        order.push(id.clone());
        groups.insert(
            id.clone(),
            ChatProject {
                id,
                name,
                kind: ProjectKind::Custom,
            },
        );
    }
    let mut page = ProjectDirectory::default();
    let mut seen = HashSet::new();
    let mut labels = HashMap::<String, Vec<(usize, &Path)>>::new();
    let home_group = ChatProject {
        id: "home".into(),
        name: String::new(),
        kind: ProjectKind::Chats,
    };
    for row in &data.rows {
        if !allowed[row.key.0.as_str()] || row.provider.is_none() {
            continue;
        }
        let path = Path::new(&row.key.0);
        let group = row.listed.then(|| {
            if let Some(group) = row.group.as_ref().and_then(|id| groups.get(id)) {
                return group.clone();
            }
            if path == home {
                return home_group.clone();
            }
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let id = format!("workspace:{}", blake3::hash(row.key.0.as_bytes()).to_hex());
            ChatProject {
                id,
                name,
                kind: ProjectKind::Workspace,
            }
        });
        page.sessions.push(SessionSummary {
            id: row.key.1.clone(),
            title: row.title.clone(),
            updated_at: row.updated.clone(),
            provider_id: row.provider.clone(),
            project_id: group.as_ref().map(|g| g.id.clone()),
            history_only: !row.listed,
            ..Default::default()
        });
        if let Some(group) = group
            && seen.insert(group.id.clone())
        {
            if group.kind == ProjectKind::Workspace {
                labels
                    .entry(group.name.clone())
                    .or_default()
                    .push((page.projects.len(), path));
            }
            page.projects.push(group);
        }
    }
    for duplicates in labels.values().filter(|v| v.len() > 1) {
        for (index, path) in duplicates {
            if let Ok(relative) = path.strip_prefix(home) {
                page.projects[*index].name = relative.to_string_lossy().replace('\\', "/");
            }
        }
    }
    if seen.insert(home_group.id.clone()) {
        page.projects.push(home_group);
    }
    for id in order {
        if seen.insert(id.clone()) {
            page.projects.push(groups.remove(&id).unwrap());
        }
    }
    page
}
