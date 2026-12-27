//! The layout owns panes, not membership. Publish membership changes only;
//! never replace the Server snapshot with the cards in one window.
use super::*;
use crate::features::computers::{LocalServerEndpoint, engine_in_process};
use po_contracts::agent::contract::chat_directory::{ChatKey, DirectoryChanges};

#[derive(Default)]
pub(super) struct LocalDirectory {
    pub(super) issue: Option<String>,
    baseline: HashSet<ChatKey>,
    pending: HashMap<ChatKey, bool>,
    hidden: HashSet<ChatKey>,
    wake: Option<async_channel::Sender<()>>,
}

fn key(session: &Session, home: &Path) -> Option<ChatKey> {
    let id = session.thread_id()?.trim();
    let root = session.folder.as_deref().unwrap_or(home);
    (!id.is_empty() && session.machine().is_local())
        .then(|| (root.to_string_lossy().into_owned(), id.to_owned()))
}

fn members(library: &Library) -> HashSet<ChatKey> {
    let home = crate::platform::paths::home_dir();
    library
        .cards
        .iter()
        .filter(|card| card.machine.is_local())
        .flat_map(|card| &card.sessions)
        .filter_map(|session| key(session, &home))
        .collect()
}

impl LocalDirectory {
    pub(super) fn capture(&mut self, library: &Library) {
        let current = members(library);
        for key in self.baseline.symmetric_difference(&current) {
            let listed = current.contains(key);
            self.pending.insert(key.clone(), listed);
            if listed {
                self.hidden.remove(key);
            } else {
                self.hidden.insert(key.clone());
            }
        }
        self.baseline = current;
        if !self.pending.is_empty()
            && let Some(wake) = &self.wake
        {
            let _ = wake.try_send(());
        }
    }

    pub(super) fn dismissed(&self, root: &Path, id: &str) -> bool {
        self.hidden
            .contains(&(root.to_string_lossy().into_owned(), id.to_owned()))
    }
}

impl Sessions {
    pub(super) fn start_directory(&mut self, cx: &mut Context<Self>) {
        // Captures and tests run in-process with their own library. They do
        // not start a Server or publish synthetic entries to a local socket.
        if engine_in_process() {
            return;
        }
        self.directory.baseline = members(&self.library);
        let (wake, rx) = async_channel::bounded(1);
        self.directory.wake = Some(wake.clone());
        self.projects.entry(Machine::Local).or_default().wake = Some(wake);
        cx.spawn(async move |this, cx| {
            let port =
                LocalServerEndpoint::expected().agent_client(&crate::platform::paths::home_dir());
            let mut revision = 0;
            loop {
                let Ok((edits, projects)) = this.update(cx, |s, _| {
                    let view = s.projects.get_mut(&Machine::Local).unwrap();
                    (
                        std::mem::take(&mut s.directory.pending),
                        std::mem::take(&mut view.pending),
                    )
                }) else {
                    break;
                };
                let batch: Vec<_> = edits.iter().map(|(k, v)| (k.clone(), *v)).collect();
                let client = port.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        // Commit explicit membership first, then subscribe before
                        // the baseline read. A concurrent insert must not fall in a gap.
                        if !batch.is_empty() {
                            client.sync_local_directory(batch, revision)?;
                        }
                        let (index, watch) = client.projects_for_grant(true, projects)?;
                        let changes = client.sync_local_directory(vec![], revision)?;
                        Ok::<_, crate::agent::contract::session_port::SessionPortError>((
                            changes, index, watch,
                        ))
                    })
                    .await;
                let Ok(watch) = this.update(cx, |s, cx| match result {
                    Ok((changes, index, watch)) => {
                        s.directory.issue = None;
                        revision = changes.revision;
                        if !changes.entries.is_empty() {
                            s.apply_directory(changes, cx);
                        }
                        s.projects.get_mut(&Machine::Local).unwrap().install(
                            &Machine::Local,
                            &mut s.library,
                            index,
                        );
                        s.persist();
                        cx.notify();
                        Some(watch)
                    }
                    Err(error) => {
                        if s.directory.issue.as_ref() != Some(&error.message) {
                            s.directory.issue = Some(error.message);
                            cx.notify();
                        }
                        for (key, listed) in edits {
                            s.directory.pending.entry(key).or_insert(listed);
                        }
                        po_platform::diagnosticln!(
                            "Server chat directory unavailable: {:?}",
                            error.code
                        );
                        None
                    }
                }) else {
                    break;
                };
                if let Some(mut changes) = watch {
                    if let futures_util::future::Either::Left((Err(_), _)) =
                        futures_util::future::select(
                            Box::pin(rx.recv()),
                            Box::pin(changes.changed()),
                        )
                        .await
                    {
                        break;
                    }
                } else {
                    if rx.is_closed() {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(5))
                        .await;
                }
            }
        })
        .detach();
    }

    pub(in crate::app) fn apply_directory(
        &mut self,
        changes: DirectoryChanges,
        cx: &mut Context<Self>,
    ) {
        let home = crate::platform::paths::home_dir();
        let mut changed = false;
        let mut existing: HashMap<_, _> = self
            .library
            .cards
            .iter()
            .filter(|c| c.machine.is_local())
            .flat_map(|c| &c.sessions)
            .filter_map(|s| Some((key(s, &home)?, s.id.clone())))
            .collect();
        for entry in changes.entries {
            // Pending edits govern membership, not metadata. The cursor
            // advances past this batch even when a local edit is pending.
            if let Some(listed) = self.directory.pending.get(&entry.key)
                && (!listed || !entry.listed)
            {
                continue;
            }
            if !entry.listed {
                self.directory.hidden.insert(entry.key.clone());
                if let Some(id) = existing.remove(&entry.key)
                    && !self.live.contains_key(&id)
                {
                    changed |= self.library.remove_session(&id).is_some();
                }
                continue;
            }
            self.directory.hidden.remove(&entry.key);
            let Some((provider, title, updated)) = entry.record else {
                continue;
            };
            // The Server already chose the title. A saved name that resembles
            // a provider default is still the name of this record.
            let title = crate::agent::contract::display_state::sanitize_session_title(&title);
            if let Some(id) = existing.get(&entry.key) {
                if let Some(session) = self.library.session_mut(id)
                    && let Some(title) = title
                {
                    changed |= session.set_record_title(title);
                }
                continue;
            }
            let title = title.unwrap_or_default().to_owned();
            let (root, thread) = entry.key;
            let root = PathBuf::from(root);
            let mut session = Session::draft((root != home).then_some(root));
            session.updated_at_ms = crate::clock::date_parse(&updated);
            session.title = title;
            session.saved = Some(RetainedItem::Chat {
                runtime: Default::default(),
                thread: Some(thread),
                runtime_id: Some(provider),
            });
            self.library
                .insert_first(Card::of(Machine::Local, None, session));
            changed = true;
        }
        if changed {
            self.directory.baseline = members(&self.library);
            self.persist();
            cx.notify();
        }
    }
}
