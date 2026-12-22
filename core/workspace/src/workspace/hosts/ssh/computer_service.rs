//! H4 entry to Exec, file and Git operations of the Computer Service.
use super::*;

impl Connection {
    pub(super) fn exec_command(
        &mut self,
        id: ChannelId,
        command: &str,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        if command.is_empty() || command.len() > 64 * 1024 || command.contains('\0') {
            return session.channel_failure(id);
        }
        self.start(
            id,
            super::super::exec::Run::Command(command.to_owned()),
            session,
        )
    }

    pub(super) fn files(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        if !self.allows(Capability::Read) {
            return session.channel_failure(id);
        }
        let Some(channel) = self.channels.remove(&id) else {
            return session.channel_failure(id);
        };
        session.channel_success(id)?;
        let (host, folder) = (self.host.clone(), self.folder.clone());
        let allow: lines::Allow = {
            let (host, folder) = (host.clone(), folder.clone());
            Arc::new(move |capability| host.allows(&folder, Some(capability)))
        };
        tokio::spawn(lines::serve(
            channel.into_stream(),
            host.files.clone(),
            host.git.clone(),
            folder,
            allow,
        ));
        Ok(())
    }
}
