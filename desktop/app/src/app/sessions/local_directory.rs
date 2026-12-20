//! The layout owns panes, not membership. Publish membership changes only;
//! never replace the Host snapshot with the cards in one window.
use super::*;
use po_agent::agent::storage::{
    chat_directory::{ChatKey, DirectoryChanges},
    chat_record_store::ChatRecordStore,
};

#[derive(Default)]
pub(super) struct LocalDirectory {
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
        if cfg!(test) {
            return;
        }
        self.directory.baseline = members(&self.library);
        let (wake, rx) = async_channel::bounded(1);
        self.directory.wake = Some(wake);
        let opening = cx.background_executor().spawn(async move {
            ChatRecordStore::open(crate::platform::data_dir().join("agent-runtime/chats.sqlite"))
        });
        cx.spawn(async move |this, cx| {
            let store = opening.await;
            let mut revision = 0;
            loop {
                let Ok(edits) = this.update(cx, |s, _| std::mem::take(&mut s.directory.pending))
                else {
                    break;
                };
                let batch = edits.iter().map(|(k, v)| (k.clone(), *v)).collect();
                let result = store.sync_directory(batch, revision).await;
                if this
                    .update(cx, |s, cx| match result {
                        Ok(changes) => {
                            revision = changes.revision;
                            if !changes.entries.is_empty() {
                                s.apply_directory(changes, cx);
                            }
                        }
                        Err(error) => {
                            for (key, listed) in edits {
                                s.directory.pending.entry(key).or_insert(listed);
                            }
                            po_platform::diagnosticln!(
                                "Chat directory refresh failed: {}",
                                error.message
                            );
                        }
                    })
                    .is_err()
                {
                    break;
                }
                let timer = cx
                    .background_executor()
                    .timer(std::time::Duration::from_secs(5));
                if let futures_util::future::Either::Left((Err(_), _)) =
                    futures_util::future::select(Box::pin(rx.recv()), Box::pin(timer)).await
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_directory(&mut self, changes: DirectoryChanges, cx: &mut Context<Self>) {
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
            // A user action while this read was in flight wins the next write.
            if self.directory.pending.contains_key(&entry.key) {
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
            if let Some(id) = existing.get(&entry.key) {
                if !self.live.contains_key(id)
                    && let Some(session) = self.library.session_mut(id)
                    && !title.is_empty()
                    && session.title != title
                {
                    session.title = title.clone();
                    if let Some(RetainedItem::Chat { title: saved, .. }) = &mut session.saved {
                        *saved = title;
                    }
                    changed = true;
                }
                continue;
            }
            let (root, thread) = entry.key;
            let root = PathBuf::from(root);
            let mut session = Session::draft((root != home).then_some(root));
            session.updated_at_ms = crate::clock::date_parse(&updated);
            session.title = title.clone();
            session.saved = Some(RetainedItem::Chat {
                runtime: Default::default(),
                thread: Some(thread),
                title,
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
