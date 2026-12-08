//! [`EngineLink`]: how the chat reaches a session whose machine reports its
//! whole state (see `MachineCapabilities::reports_session_state`).
//!
//! The chat goes through the session client and the machine's port
//! ([`EngineLink::Port`]). Until that path has been compared in daily use,
//! `PUPPYONE_LEGACY_LOCAL_CHAT=1` still drives this computer's engine
//! directly ([`EngineLink::Direct`]); that arm goes once the comparison is
//! done.
use crate::agent::contract::dto::PromptMention;
use crate::agent::contract::protocol::ApprovalDecision;
use crate::agent::contract::session_port::{
    AgentControllerState, InputPart, QuestionAnswerEntry, SessionBindingMode, SessionCommand,
    SessionCommandOutcome, SessionPortError,
};
use crate::features::chat_session::QuestionResolution;
use crate::features::chat_session::session::UnifiedSessionController;
use crate::features::desktop_agent::{
    AgentFile, AgentFileSource, AgentSessionController, create_agent_file_visual_preview,
};
use futures_util::future::LocalBoxFuture;
use std::path::Path;
use std::rc::Rc;

/// Whether new local chats still drive the engine directly.
pub fn legacy_local_chat() -> bool {
    std::env::var("PUPPYONE_LEGACY_LOCAL_CHAT").is_ok_and(|v| v == "1")
}

/// The way to a session whose machine reports its whole state.
#[derive(Clone)]
pub(in crate::features::chat_session) enum EngineLink {
    /// The session client over the machine's port.
    Port(UnifiedSessionController),
    /// Legacy: this computer's engine, driven directly.
    Direct(AgentSessionController),
}

type Outcome = Result<SessionCommandOutcome, SessionPortError>;

impl EngineLink {
    /// The session's whole state, with the chat's draft.
    pub fn state(&self) -> Option<AgentControllerState> {
        match self {
            Self::Port(client) => client.snapshot().engine.map(|state| *state),
            Self::Direct(engine) => Some(engine.get_snapshot()),
        }
    }

    /// The chat is bound to one runtime or saved session.
    pub fn binding_locked(&self) -> bool {
        match self {
            Self::Port(client) => client.snapshot().binding_mode != SessionBindingMode::Unbound,
            Self::Direct(engine) => engine.binding_locked(),
        }
    }

    /// The folder the session works in.
    pub fn workspace_root(&self) -> String {
        match self {
            Self::Port(client) => client.workspace_root().unwrap_or_default(),
            Self::Direct(engine) => engine.workspace_root().to_owned(),
        }
    }

    /// The preview URL of the staged reference `id`.
    pub fn reference_preview(&self, id: &str) -> Option<String> {
        match self {
            Self::Port(client) => client
                .snapshot()
                .reference_previews
                .into_iter()
                .find(|(k, _)| k == id)
                .map(|(_, url)| url),
            Self::Direct(engine) => engine.get_reference_preview_url(id),
        }
    }

    pub fn set_draft(&self, text: &str, mentions: &[PromptMention]) {
        match self {
            Self::Port(client) => client.set_draft_document(text.to_owned(), mentions.to_vec()),
            Self::Direct(engine) => engine.set_draft_document(text, mentions),
        }
    }

    /// Sends `text` (the draft) with the draft's staged references.
    pub fn submit(&self, text: &str) {
        match self {
            Self::Port(client) => {
                let state = client.snapshot();
                let mut parts = vec![InputPart::Text {
                    text: text.to_owned(),
                }];
                parts.extend(
                    state
                        .engine
                        .iter()
                        .flat_map(|engine| engine.references.iter())
                        .map(|r| InputPart::StagedReference { id: r.id.clone() }),
                );
                let _ = client.submit(parts);
            }
            Self::Direct(engine) => drop(engine.submit(text)),
        }
    }

    pub fn stop(&self) {
        match self {
            Self::Port(client) => client.stop(),
            Self::Direct(engine) => drop(engine.stop()),
        }
    }

    pub fn select_model(&self, model: &str) {
        match self {
            Self::Port(client) => client.set_controls(Some(model.to_owned()), None, None),
            Self::Direct(engine) => engine.select_model(Some(model)),
        }
    }

    pub fn select_effort(&self, effort: &str) {
        match self {
            Self::Port(client) => client.set_controls(None, Some(effort.to_owned()), None),
            Self::Direct(engine) => engine.select_effort(Some(effort)),
        }
    }

    pub fn select_mode(&self, mode: &str) {
        match self {
            Self::Port(client) => client.set_controls(None, None, Some(mode.to_owned())),
            Self::Direct(engine) => engine.select_mode(Some(mode)),
        }
    }

    /// Answers the pending approval with `decision` (`accept`, …).
    pub fn resolve_approval(&self, call_id: &str, decision: &str) {
        match self {
            Self::Port(client) => client.resolve_approval(
                call_id.to_owned(),
                uuid::Uuid::new_v4().to_string(),
                matches!(decision, "accept" | "acceptForSession"),
                Some(decision.to_owned()),
            ),
            Self::Direct(engine) => {
                if let Some(decision) = ApprovalDecision::parse(decision) {
                    drop(engine.resolve_approval(decision));
                }
            }
        }
    }

    pub fn resolve_question(&self, request_id: &str, resolution: QuestionResolution) {
        match self {
            Self::Port(client) => {
                let rejected = resolution.rejected == Some(true);
                let answers = resolution
                    .answers
                    .unwrap_or_default()
                    .into_iter()
                    .enumerate()
                    .map(|(index, answers)| QuestionAnswerEntry {
                        question_id: index.to_string(),
                        answers,
                    })
                    .collect();
                client.resolve_question(request_id.to_owned(), answers, rejected);
            }
            Self::Direct(engine) => drop(engine.resolve_question(resolution)),
        }
    }

    /// Runs `command` on the machine.
    pub fn command(&self, command: SessionCommand) -> LocalBoxFuture<'static, Outcome> {
        match self {
            Self::Port(client) => {
                let outcome = client.command(command);
                Box::pin(async move {
                    outcome.recv().await.unwrap_or_else(|_| {
                        Err(SessionPortError::unavailable("The session has closed."))
                    })
                })
            }
            Self::Direct(engine) => direct_command(engine, command),
        }
    }

    /// Runs `command` without waiting for it.
    pub fn send(&self, command: SessionCommand) {
        match self {
            Self::Port(client) => drop(client.command(command)),
            // The engine starts each operation when asked; nobody needs to
            // await it.
            Self::Direct(engine) => drop(direct_command(engine, command)),
        }
    }
}

/// The legacy arm of [`EngineLink::command`], mirroring
/// `session_ports::local`'s mapping.
fn direct_command(
    engine: &AgentSessionController,
    command: SessionCommand,
) -> LocalBoxFuture<'static, Outcome> {
    use SessionCommandOutcome::{Accepted, Added, Done};
    let failed =
        |e: crate::agent::agent_error::AgentError| SessionPortError::unavailable(e.message);
    match command {
        SessionCommand::Discover { refresh } => {
            let task = engine.retry_or_refresh(refresh);
            Box::pin(async move { task.await.map(|_| Done).map_err(failed) })
        }
        SessionCommand::Prepare => {
            let task = engine.prepare_session();
            Box::pin(async move { Ok(Accepted(task.await)) })
        }
        SessionCommand::RefreshModelConnections => {
            let task = engine.refresh_model_connections();
            Box::pin(async move {
                task.await;
                Ok(Done)
            })
        }
        SessionCommand::StartModelConnection { model } => {
            let task = engine.start_new_model_connection(&model);
            Box::pin(async move {
                task.await;
                Ok(Done)
            })
        }
        SessionCommand::StageFiles { files } => {
            let files = files
                .into_iter()
                .map(|file| AgentFile {
                    name: file.name,
                    mime: file.mime,
                    size: file.size,
                    source: match (file.path, file.bytes) {
                        (Some(path), _) => AgentFileSource::Path(path),
                        (None, bytes) => AgentFileSource::Bytes(Rc::new(
                            bytes.map(|b| (*b).clone()).unwrap_or_default(),
                        )),
                    },
                })
                .collect();
            let task = engine.stage_external_files(files);
            Box::pin(async move { task.await.map(Added).map_err(failed) })
        }
        SessionCommand::AddWorkspacePaths { paths } => {
            let previews = paths
                .iter()
                .filter_map(|path| {
                    let name = Path::new(path).file_name()?.to_string_lossy().into_owned();
                    let file = AgentFile {
                        mime: crate::features::chat_session::mime_for(&name).into(),
                        name,
                        size: 0.,
                        source: AgentFileSource::Path(path.clone()),
                    };
                    Some((path.clone(), create_agent_file_visual_preview(&file)?))
                })
                .collect();
            let task = engine.add_workspace_paths(paths, previews);
            Box::pin(async move { task.await.map(Added).map_err(failed) })
        }
        SessionCommand::AddPathText { text } => {
            let task = engine.add_path_text_or_draft(&text);
            Box::pin(async move { task.await.map(Accepted).map_err(failed) })
        }
        SessionCommand::RemoveReference { id } => {
            engine.remove_reference(&id);
            Box::pin(async { Ok(Done) })
        }
        SessionCommand::RetryReference { id } => {
            engine.retry_reference(&id);
            Box::pin(async { Ok(Done) })
        }
        SessionCommand::RetryDisplay => {
            let task = engine.retry_display_recovery();
            Box::pin(async move {
                task.await;
                Ok(Done)
            })
        }
        SessionCommand::PauseDisplay => {
            engine.pause_display_recovery();
            Box::pin(async { Ok(Done) })
        }
        SessionCommand::ContinueFromRecovery { turn_id, prompt } => {
            let task = engine.continue_from_recovery(&turn_id, &prompt);
            Box::pin(async move { task.await.map(Accepted).map_err(failed) })
        }
        SessionCommand::ManageExecutions => match engine.manage_executions() {
            Some(task) => Box::pin(async move { task.await.map(|_| Done).map_err(failed) }),
            None => Box::pin(async {
                Err(SessionPortError::unsupported(
                    "This computer's Agent host cannot manage executions.",
                ))
            }),
        },
    }
}
