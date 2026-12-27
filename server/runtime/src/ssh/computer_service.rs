//! Dispatch Execute, Files and Git operations to their Server modules.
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
            super::super::process_channel::Run::Command(command.to_owned()),
            session,
        )
    }

    pub(super) fn files(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), russh::Error> {
        if self.authorize(Capability::Read).is_none() {
            return session.channel_failure(id);
        }
        let Some(channel) = self.channels.remove(&id) else {
            return session.channel_failure(id);
        };
        let Some(files) = self.server.files.clone() else {
            return session.channel_failure(id);
        };
        session.channel_success(id)?;
        let (server, folder) = (self.server.clone(), self.folder.clone());
        let allow = self.permission_check();
        let once = !self.desktop();
        if once {
            self.authority = None;
        }
        tokio::spawn(crate::files::channel::serve_files(
            channel.into_stream(),
            files,
            server.git.clone(),
            folder,
            allow,
            once,
            server.file_activity.clone(),
        ));
        Ok(())
    }
}
