//! H4 entry to the Agent Service. Channel 1 owns the conversation.
use super::super::{agent_session, exec::Run, protocol};
use super::*;

impl Connection {
    /// Legacy PTY launchers use SSH exec framing but are Agent operations.
    pub(super) fn launch_agent(
        &mut self,
        id: ChannelId,
        launcher: &str,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        if !self.desktop() {
            return session.channel_failure(id);
        }
        let run = if launcher.ends_with(protocol::SIGN_IN_FLAG) {
            let Some(agent) = protocol::signing_in(launcher) else {
                return session.channel_failure(id);
            };
            Run::SignIn(agent.to_owned())
        } else if protocol::is_agent_launcher(launcher) {
            Run::Agent(launcher.to_owned())
        } else {
            return session.channel_failure(id);
        };
        self.start(id, run, session)
    }

    pub(super) fn agent_session(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        let Some(grant) = self
            .host
            .folders
            .resolve(&self.folder)
            .filter(|g| g.active && g.capabilities.contains(&Capability::Agent))
        else {
            return session.channel_failure(id);
        };
        if agent_session::is_home_directory(&grant.root)
            && (self.host.agent_bridge_dir.is_some()
                || !self
                    .host
                    .folders
                    .is_personal_home(&self.folder, &grant.root))
        {
            return session.channel_failure(id);
        }
        let (host, folder) = (self.host.clone(), self.folder.clone());
        let allow: lines::Allow = {
            let (host, folder) = (host.clone(), folder.clone());
            Arc::new(move |capability| host.allows(&folder, Some(capability)))
        };
        if let Some(bridge_dir) = self.host.agent_bridge_dir.clone() {
            let Some(channel) = self.channels.remove(&id) else {
                return session.channel_failure(id);
            };
            session.channel_success(id)?;
            let key = host.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
            host.channel_stops
                .lock()
                .unwrap()
                .insert(key, (folder.clone(), Capability::Agent, stop_tx));
            let stops = host.channel_stops.clone();
            tokio::spawn(async move {
                agent_session::forward_ssh_channel(
                    channel.into_stream(),
                    bridge_dir,
                    folder,
                    grant.root,
                    grant.capabilities,
                    allow,
                    stop_rx,
                )
                .await;
                stops.lock().unwrap().remove(&key);
            });
            return Ok(());
        }
        let Some(service) = self.host.agent_sessions.clone() else {
            return session.channel_failure(id);
        };
        let Some(channel) = self.channels.remove(&id) else {
            return session.channel_failure(id);
        };
        session.channel_success(id)?;
        let resolve_root: agent_session::server::RootResolver = {
            let folders = host.folders.clone();
            Arc::new(move |fid| {
                folders
                    .resolve(fid)
                    .filter(|g| {
                        g.active
                            && g.capabilities.contains(&Capability::Agent)
                            && (!agent_session::is_home_directory(&g.root)
                                || folders.is_personal_home(fid, &g.root))
                    })
                    .map(|g| g.root)
            })
        };
        // Latch a withdrawal on this channel even if the folder is
        // shared again before an in-flight request finishes.
        let key = host.next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (tx, stop) = tokio::sync::watch::channel(false);
        let stops = host.channel_stops.clone();
        stops
            .lock()
            .unwrap()
            .insert(key, (folder.clone(), Capability::Agent, tx));
        let revoked = stop.clone();
        let still_allowed: lines::Allow = Arc::new(move |cap| !*revoked.borrow() && allow(cap));
        tokio::spawn(async move {
            if still_allowed(Capability::Agent) {
                agent_session::server::serve_until(
                    channel.into_stream(),
                    service,
                    folder,
                    resolve_root,
                    still_allowed,
                    stop,
                )
                .await;
            }
            stops.lock().unwrap().remove(&key);
        });
        Ok(())
    }
}
