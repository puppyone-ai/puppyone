//! A standalone chat is renamed by the Server that owns its record.
//! Layout names are reserved for split workspaces and non-chat cards.
use super::*;
use crate::features::cloud::agent_compute::{self, AgentChoice, global_computer_agents};
use crate::features::session_ports::AgentClient;

type Rename = Box<dyn FnOnce() -> Result<String, String> + Send>;

fn rename_request(session: &Session, title: String, cx: &mut App) -> Result<Rename, String> {
    let missing = || crate::localization::t("agent.history.openError.sessionNotFound").to_owned();
    let id = session.thread_id().ok_or_else(missing)?.to_owned();
    if let Some(project) = &session.cloud_project {
        let Some(RetainedItem::Chat {
            runtime_id: Some(agent),
            ..
        }) = &session.saved
        else {
            return Err(missing());
        };
        let store = global_computer_agents(cx);
        let choice = AgentChoice {
            agent: agent.clone(),
            model: None,
            effort: None,
        };
        let port = agent_compute::store::computer_port(&store, project, choice, cx)?;
        return Ok(Box::new(move || {
            port.rename_session(id, title).map_err(|e| e.message)
        }));
    }
    let port = if let Some(device) = &session.remote_device {
        let folder = session.remote_folder.as_deref().ok_or_else(missing)?;
        let (servers, name, _) = AgentBenchLauncher::remote_computer(device, folder, cx)?;
        AgentClient::remote_ssh(servers, folder.to_owned(), name)
    } else {
        let root = session
            .folder
            .clone()
            .unwrap_or_else(crate::platform::paths::home_dir);
        AgentClient::local_socket(
            crate::platform::paths::server_data_dir(),
            root.to_string_lossy().into_owned(),
            None,
        )
    };
    Ok(Box::new(move || {
        port.rename_session(id, title).map_err(|e| e.message)
    }))
}

impl Sessions {
    pub fn rename_card(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        if let Some(chat) = self.library.card(id).and_then(Card::single_chat) {
            let name = name.trim();
            if !name.is_empty() && (chat.import_name || chat.title != name) {
                self.rename_chat(chat.clone(), name.to_owned(), cx);
            }
        } else if self.library.rename_card(id, name) {
            self.persist();
            cx.notify();
        }
    }

    pub(super) fn import_titles(&mut self, machine: &Machine, cx: &mut Context<Self>) {
        let pending: Vec<_> = self
            .library
            .cards
            .iter()
            .filter(|c| &c.machine == machine)
            .flat_map(|c| &c.sessions)
            .filter(|s| s.import_name && !self.renaming.contains(&s.id))
            .cloned()
            .collect();
        for chat in pending {
            let title = chat.title.clone();
            self.rename_chat(chat, title, cx);
        }
    }

    fn rename_chat(&mut self, chat: Session, title: String, cx: &mut Context<Self>) {
        if !self.renaming.insert(chat.id.clone()) {
            return;
        }
        self.rename_issue = None;
        let request = rename_request(&chat, title, cx);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { request?() })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.renaming.remove(&chat.id);
                match result {
                    Ok(title) => {
                        if s.library.accept_chat_title(&chat, title) {
                            s.persist();
                        }
                    }
                    Err(message) => s.rename_issue = Some((chat.machine(), message)),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Library {
    /// A response may outlive a tab or arrive after a move to another card.
    pub(super) fn accept_chat_title(&mut self, requested: &Session, title: String) -> bool {
        let Some(chat) = self.session_mut(&requested.id) else {
            return false;
        };
        if chat.machine() != requested.machine()
            || chat.folder != requested.folder
            || chat.remote_folder != requested.remote_folder
            || chat.thread_id().is_none()
            || chat.thread_id() != requested.thread_id()
        {
            return false;
        }
        chat.import_name = false;
        chat.title = title;
        true
    }
}
