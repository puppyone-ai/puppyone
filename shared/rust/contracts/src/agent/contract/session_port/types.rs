//! Typed domain & wire DTOs for Channel 1 (`AgentSessionPort`).
use super::capabilities::MachineCapabilities;
use super::interaction::QuestionAnswerEntry;
use crate::agent::contract::dto::{
    AccountState, Activity, ActivityMedia, Approval, LocalConnectionsSnapshot, PromptMention,
    Question,
};
use crate::agent::contract::protocol::StageFile;
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn is_false(value: &bool) -> bool {
    !*value
}

/// Allowlisted image MIME types accepted across Local, remote computer, and Cloud.
pub const ALLOWED_IMAGE_MIMES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// Visibility of a session on machines supporting team collaboration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionVisibility {
    #[default]
    Private,
    Project,
}

impl SessionVisibility {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Project => "project",
        }
    }

    pub fn from_wire(raw: Option<&str>) -> Self {
        match raw {
            Some("project") => Self::Project,
            _ => Self::Private,
        }
    }
}

/// Summary row for session history lists across all three machines.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionSummary {
    /// Opaque Server grouping, never an execution root or a folder grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// Kept in recoverable history but absent from this Server's main directory.
    #[serde(default, skip_serializing_if = "is_false")]
    pub history_only: bool,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub visibility: SessionVisibility,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_name: Option<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

/// Kind of inline attachment carried on a [`SubmitTurn`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    #[default]
    Image,
    File,
}

/// Inline base64 attachment carried in a multimodal turn submission.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InlineAttachment {
    pub kind: AttachmentKind,
    pub name: String,
    pub mime_type: String,
    pub data_base64: String,
}

impl InlineAttachment {
    /// Estimates decoded byte length from base64 payload without allocating.
    pub fn estimated_decoded_bytes(&self) -> u64 {
        let len = self
            .data_base64
            .bytes()
            .filter(|b| !b.is_ascii_whitespace())
            .count() as u64;
        (len * 3) / 4
    }

    /// Validates an image attachment against allowlisted MIME types and byte cap.
    pub fn validate_image(&self, max_bytes: u64) -> Result<(), SessionPortError> {
        if self.kind != AttachmentKind::Image {
            return Err(SessionPortError::invalid_input(
                "Only image attachments are permitted here.",
            ));
        }
        let mime = self.mime_type.trim().to_ascii_lowercase();
        if !ALLOWED_IMAGE_MIMES.contains(&mime.as_str()) {
            return Err(SessionPortError::invalid_input(format!(
                "Unsupported image MIME type: {}",
                self.mime_type
            )));
        }
        let raw = self.data_base64.trim();
        if raw.is_empty() {
            return Err(SessionPortError::invalid_input(
                "Image attachment payload is empty.",
            ));
        }
        if self.estimated_decoded_bytes() > max_bytes {
            return Err(SessionPortError::payload_too_large(format!(
                "Image '{}' exceeds maximum byte budget of {} bytes.",
                self.name, max_bytes
            )));
        }
        Ok(())
    }
}

/// Non-secret selection scoped to one private local chat. A folder revision
/// is a ceiling on what the next turn may request, never a grant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatComputer {
    pub account: String,
    pub device: String,
    pub registration: String,
    pub alias: String,
    pub reads: Vec<(String, i64)>,
    pub commands: Vec<(String, i64)>,
}

impl ChatComputer {
    pub fn valid(&self) -> bool {
        let id = |s: &str| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control);
        self.account.len() == 64
            && self.account.bytes().all(|b| b.is_ascii_hexdigit())
            && id(&self.device)
            && id(&self.registration)
            && id(&self.alias)
            && self.alias.len() <= 256
            && self
                .alias
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
            && self.reads.len() <= 256
            && self.commands.len() <= 256
            && self
                .reads
                .iter()
                .chain(&self.commands)
                .all(|(folder, _)| id(folder))
    }
}

/// Compare the complete set, including registration and grant revisions.
/// Never merge a stale window's selection back into a live chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatComputerUpdate {
    pub expected: Vec<ChatComputer>,
    pub next: Vec<ChatComputer>,
}

impl ChatComputer {
    pub fn valid_set(list: &[Self]) -> bool {
        list.len() <= MAX_CHAT_COMPUTERS
            && list.iter().enumerate().all(|(i, c)| {
                c.valid()
                    && list[..i].iter().all(|p| {
                        p.account == c.account
                            && p.device != c.device
                            && p.alias.to_lowercase() != c.alias.to_lowercase()
                    })
            })
    }
}

// Bound per-turn IPC listeners and the serialized admission payload.
pub const MAX_CHAT_COMPUTERS: usize = 16;

/// Only an explicit picker action may replace a previous selection.
/// The Server consumes this field before handing the invocation to the engine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComputerIntent {
    pub selection: ChatComputer,
    pub explicit: bool,
}

/// Only a formatting hint for a Provider. Never interpreted as an authorization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputerShell {
    #[default]
    Project,
    PowerShell,
    Posix,
    Multiple,
}

impl ComputerShell {
    pub fn guidance(self) -> &'static str {
        match self {
            Self::Project => "Use POSIX sh in the selected sandboxed project.",
            Self::PowerShell => {
                "The target runs Windows PowerShell in the user's home. Use PowerShell syntax."
            }
            Self::Posix => {
                "Use POSIX shell syntax. The starting directory is the target user's home."
            }
            Self::Multiple => {
                "Several scopes are available. Use a command valid across them or ask the user to select a specific scope under @."
            }
        }
    }
}

/// Invocation for one turn. No credentials travel through Channel 1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComputerReference {
    /// One private directory endpoint, never an implicit pin or permission.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub directory: bool,
    #[serde(default)]
    pub shell: ComputerShell,
    pub alias: String,
    pub endpoint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<Box<ComputerIntent>>,
}

/// Preserve the original one-device adapter payload. Multiple devices
/// each have an independent endpoint, shell and revocable lease.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ComputerReferences {
    One(ComputerReference),
    Many(Vec<ComputerReference>),
}

impl ComputerReferences {
    pub fn entries(&self) -> &[ComputerReference] {
        match self {
            Self::One(r) => std::slice::from_ref(r),
            Self::Many(v) => v,
        }
    }

    pub fn valid(&self) -> bool {
        let refs = self.entries();
        !refs.is_empty()
            && refs.len() <= MAX_CHAT_COMPUTERS
            && (refs.len() == 1 || !refs.iter().any(|r| r.directory))
            && refs.iter().enumerate().all(|(i, r)| {
                r.intent.is_none() && r.valid() && refs[..i].iter().all(|p| !r.conflicts_with(p))
            })
    }

    pub fn find(&self, alias: &str) -> Option<&ComputerReference> {
        self.entries().iter().find(|r| r.alias == alias)
    }
}

impl ComputerReference {
    fn conflicts_with(&self, other: &Self) -> bool {
        self.alias.to_lowercase() == other.alias.to_lowercase() || self.endpoint == other.endpoint
    }

    pub fn valid(&self) -> bool {
        (!self.directory || (self.intent.is_none() && self.alias == "directory"))
            && !self.alias.is_empty()
            && self.alias.len() <= 256
            && self
                .alias
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
            && self
                .intent
                .as_ref()
                .is_none_or(|i| i.selection.alias == self.alias && i.selection.valid())
            && Self::valid_endpoint(&self.endpoint)
    }

    pub fn valid_endpoint(endpoint: &str) -> bool {
        let path = std::path::Path::new(endpoint);
        endpoint.len() <= 4096
            && !endpoint.chars().any(char::is_control)
            && path.is_absolute()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|name| name.strip_prefix("po-turn-"))
                .is_some_and(|id| {
                    !id.is_empty()
                        && id
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                })
    }
}

/// One typed part of a user's turn submission (`SubmitTurn`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputPart {
    Text {
        text: String,
    },
    WorkspaceMention {
        relative_path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display_name: Option<String>,
    },
    Computer(ComputerReference),
    Attachment(InlineAttachment),
    /// A draft reference the machine staged itself
    /// ([`super::AttachmentCapabilities::staging`]), by its id.
    StagedReference {
        id: String,
    },
}

/// Unified, idempotent user turn submission across Local, remote computer, and Cloud.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubmitTurn {
    /// Client-generated UUID ensuring retries never duplicate execution.
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<SessionVisibility>,
    #[serde(default)]
    pub parts: Vec<InputPart>,
    /// Atomic reference spans inside the text, in UTF-16 units, for machines
    /// that keep the draft's references themselves
    /// ([`super::AttachmentCapabilities::staging`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<PromptMention>,
}

impl SubmitTurn {
    pub fn computers(&self) -> impl Iterator<Item = &ComputerReference> {
        self.parts.iter().filter_map(|part| match part {
            InputPart::Computer(reference) => Some(reference),
            _ => None,
        })
    }

    pub fn provider_computers(&self) -> Option<ComputerReferences> {
        let mut refs = self.computers().cloned().collect::<Vec<_>>();
        match refs.len() {
            0 => None,
            1 => refs.pop().map(ComputerReferences::One),
            _ => Some(ComputerReferences::Many(refs)),
        }
    }

    pub fn computer(&self) -> Option<&ComputerReference> {
        self.computers().next()
    }

    /// Joins text & mention parts into the canonical user prompt text.
    pub fn prompt_text(&self) -> String {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                InputPart::Text { text } => out.push_str(text),
                InputPart::WorkspaceMention { relative_path, .. } => {
                    if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                        out.push(' ');
                    }
                    out.push('@');
                    out.push_str(relative_path);
                }
                InputPart::Computer(_)
                | InputPart::Attachment(_)
                | InputPart::StagedReference { .. } => {}
            }
        }
        out
    }

    /// Returns all image attachments attached to this turn.
    pub fn image_attachments(&self) -> Vec<&InlineAttachment> {
        self.parts
            .iter()
            .filter_map(|part| match part {
                InputPart::Attachment(att) if att.kind == AttachmentKind::Image => Some(att),
                _ => None,
            })
            .collect()
    }

    /// Returns all workspace-relative mentions referenced by this turn.
    pub fn workspace_mentions(&self) -> Vec<&str> {
        self.parts
            .iter()
            .filter_map(|part| match part {
                InputPart::WorkspaceMention { relative_path, .. } => Some(relative_path.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Validates this submission against the target machine's advertised
    /// [`MachineCapabilities`] before dispatching over Channel 1.
    pub fn validate_for(&self, caps: &MachineCapabilities) -> Result<(), SessionPortError> {
        if self.request_id.trim().is_empty() {
            return Err(SessionPortError::invalid_input(
                "SubmitTurn requires a non-empty request_id.",
            ));
        }
        let mut computers: Vec<&ComputerReference> = Vec::new();
        let mut image_count = 0usize;
        let mut has_content = !self.prompt_text().trim().is_empty();
        for part in &self.parts {
            if let InputPart::Computer(reference) = part {
                if !caps.machine_kind.accepts_client_lease(
                    self.visibility == Some(super::SessionVisibility::Project),
                ) || (reference.directory && !caps.supports_chat_directory())
                    || (!computers.is_empty() && (reference.directory || computers[0].directory))
                    || computers.len() >= MAX_CHAT_COMPUTERS
                    || (!computers.is_empty() && !caps.supports_chat_computers())
                    || computers.iter().any(|r| r.conflicts_with(reference))
                    || !reference.valid()
                {
                    return Err(SessionPortError::invalid_input(
                        "Select distinct computers in a private local chat.",
                    ));
                }
                computers.push(reference);
            }
            if let InputPart::StagedReference { .. } = part {
                if !caps.attachments.staging {
                    return Err(SessionPortError::unsupported(
                        "Target machine does not stage draft references.",
                    ));
                }
                has_content = true;
            }
            if let InputPart::Attachment(att) = part {
                match att.kind {
                    AttachmentKind::Image => {
                        if !caps.attachments.images {
                            return Err(SessionPortError::unsupported(
                                "Target machine does not support image attachments.",
                            ));
                        }
                        image_count += 1;
                        if image_count > caps.attachments.max_images {
                            return Err(SessionPortError::invalid_input(format!(
                                "At most {} image attachments are allowed per turn.",
                                caps.attachments.max_images
                            )));
                        }
                        att.validate_image(caps.attachments.max_image_bytes)?;
                        has_content = true;
                    }
                    AttachmentKind::File => {
                        if !caps.attachments.files {
                            return Err(SessionPortError::unsupported(
                                "Target machine does not support raw file attachments; mention a workspace path instead.",
                            ));
                        }
                        has_content = true;
                    }
                }
            }
        }
        if !has_content {
            return Err(SessionPortError::invalid_input(
                "SubmitTurn requires prompt text or at least one attachment.",
            ));
        }
        if self.visibility == Some(SessionVisibility::Project)
            && !caps.collaboration.team_visibility
        {
            return Err(SessionPortError::unsupported(
                "Target machine does not support project-shared session visibility.",
            ));
        }
        Ok(())
    }
}

/// Unified durable run lifecycle state across Local, remote computer, and Cloud.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DurableRunState {
    #[default]
    Queued,
    Running,
    WaitingApproval,
    Publishing,
    Succeeded,
    Stopped,
    Failed,
    Conflict,
    OutcomeUnknown,
}

impl DurableRunState {
    pub const fn is_active(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Running | Self::WaitingApproval | Self::Publishing
        )
    }

    pub const fn is_terminal(self) -> bool {
        !self.is_active()
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::WaitingApproval => "waiting_approval",
            Self::Publishing => "publishing",
            Self::Succeeded => "succeeded",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Conflict => "conflict",
            Self::OutcomeUnknown => "outcome_unknown",
        }
    }

    pub fn from_wire(raw: &str) -> Self {
        match raw {
            "queued" => Self::Queued,
            "running" => Self::Running,
            "waiting_approval" => Self::WaitingApproval,
            "publishing" => Self::Publishing,
            "succeeded" | "completed" => Self::Succeeded,
            "stopped" | "cancelled" | "canceled" => Self::Stopped,
            "conflict" => Self::Conflict,
            "outcome_unknown" | "outcome-unknown" => Self::OutcomeUnknown,
            _ => Self::Failed,
        }
    }
}

/// A transcript event that is not a tool. Keep the native sequence for
/// interleaving events at the same assistant-text boundary.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DurableActivity {
    pub activity: Activity,
    pub text_offset: u64,
}

/// Native step identity and presentation metadata. Independent of provider
/// controlled input, so a tool argument can never become an approval request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ToolOrigin {
    pub kind: String,
    pub label_code: Option<String>,
    pub sequence: i64,
    pub created_at_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval: Option<Approval>,
}

/// Unified tool execution record inside a [`DurableRun`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DurableToolCall {
    pub call_id: String,
    pub name: String,
    #[serde(default)]
    pub input: Value,
    /// `waiting | approved | rejected | executing | completed | failed`.
    pub state: String,
    #[serde(default)]
    pub output_text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<ActivityMedia>,
    #[serde(default)]
    pub is_error: bool,
    /// Where the step stands in the run's `assistantText`: the byte length
    /// of the text the Agent had written before the step began (a message
    /// boundary). A reader shows the text up to here, then the step, then
    /// the rest. Absent from machines that do not record it; their steps
    /// all come before the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_offset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Box<ToolOrigin>>,
}

/// Visual or rich-document artifact kind emitted by an Agent turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    #[default]
    Image,
    Html,
    Svg,
    Document,
    TableData,
    Media,
    Whiteboard,
    WebUrl,
}

impl ArtifactKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Html => "html",
            Self::Svg => "svg",
            Self::Document => "document",
            Self::TableData => "table_data",
            Self::Media => "media",
            Self::Whiteboard => "whiteboard",
            Self::WebUrl => "web_url",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "image" => Some(Self::Image),
            "html" | "htm" => Some(Self::Html),
            "svg" => Some(Self::Svg),
            "document" | "pdf" | "markdown" | "md" => Some(Self::Document),
            "table_data" | "table" | "csv" | "sheet" | "database" => Some(Self::TableData),
            "media" | "video" | "audio" => Some(Self::Media),
            "whiteboard" | "canvas" => Some(Self::Whiteboard),
            "web_url" | "url" => Some(Self::WebUrl),
            _ => None,
        }
    }
}

/// Authoritative location or inline payload backing a [`RunArtifact`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ArtifactSource {
    /// Relative path inside the session's workspace, lazily fetched via Channel 2.
    WorkspacePath { relative_path: String },
    /// Self-contained inline HTML document (not yet saved to disk).
    InlineHtml { html: String },
    /// Inline base64-encoded binary blob (e.g. tool screenshot or plot).
    InlineBlob {
        mime_type: String,
        data_base64: String,
    },
    /// External HTTP(S) preview URL.
    ExternalUrl { url: String },
}

/// First-class visual or rich artifact produced during a [`DurableRun`].
///
/// Channel 1 transmits lightweight metadata (plus an optional small
/// `preview_png_base64` thumbnail so sleeping Cloud Sandboxes still render
/// instant previews without waking compute); full bytes remain on Channel 2
/// (`Workspace`) whenever backed by [`ArtifactSource::WorkspacePath`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunArtifact {
    pub id: String,
    pub kind: ArtifactKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub source: ArtifactSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_png_base64: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by_tool: Option<String>,
    /// Monotonic revision stamp (e.g. `"{len}:{modified_ms}"`) used to refresh
    /// cached previews when a later turn overwrites the same workspace file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_revision: Option<String>,
}

/// State of the last assistant message, independent of the enclosing run.
/// Missing on older Channel 1 records, not evidence of a completed message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyPhase {
    Streaming,
    Completed,
}

/// A turn's durable run: the receipt `submit` answers with, what `control`
/// answers, and what a machine that speaks runs reports
/// ([`super::RunSource`]: its runs, `Reset` / `Terminal` events).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DurableRun {
    pub id: String,
    pub session_id: String,
    pub request_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    pub prompt: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<InlineAttachment>,
    pub state: DurableRunState,
    pub sequence: u64,
    #[serde(default)]
    pub stop_requested: bool,
    #[serde(default)]
    pub assistant_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_phase: Option<ReplyPhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Why the run failed, in words a person can read: the Agent's own
    /// sentence, or the Server's when the turn never reached the Agent.
    /// `error_code` is only the category. Older machines omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<DurableToolCall>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub activities: Vec<DurableActivity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<Question>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<RunArtifact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_name: Option<String>,
    #[serde(default)]
    pub visibility: SessionVisibility,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl DurableRun {
    pub fn append_reply(&mut self, delta: &str) {
        if !delta.is_empty() {
            self.assistant_text.push_str(delta);
            self.reply_phase = Some(ReplyPhase::Streaming);
        }
    }

    /// Legacy snapshots have no message boundary. Infer an unfinished tail only
    /// for an executing run. The empty pre-token slot is never visible output.
    pub fn reply_streaming(&self) -> bool {
        self.state == DurableRunState::Running
            && !self.stop_requested
            && !self.awaiting_confirmation()
            && self.reply_phase != Some(ReplyPhase::Completed)
    }

    /// A turn may still be active without accepting answers (queued, stopping, publishing).
    pub fn accepts_answers(&self) -> bool {
        !self.stop_requested
            && matches!(
                self.state,
                DurableRunState::Running | DurableRunState::WaitingApproval
            )
    }

    pub fn has_pending_approval(&self) -> bool {
        self.accepts_answers() && self.tools.iter().any(|tool| tool.state == "waiting")
    }

    /// The task may still be running. A warning replaces the progress
    /// indicator while the same run stays subscribed for its actual outcome.
    pub fn stop_pending(&self) -> bool {
        self.state.is_active()
            && self.stop_requested
            && self.error_code.as_deref() != Some("interrupt_outcome_unknown")
    }

    pub fn awaiting_confirmation(&self) -> bool {
        self.state.is_active()
            && matches!(
                self.error_code.as_deref(),
                Some("interrupt_outcome_unknown" | "outcome_unknown")
            )
    }
}

/// Incremental, cursor-ordered event payload emitted by a [`DurableRun`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RunEventKind {
    TextDelta {
        delta: String,
    },
    ToolStarted {
        tool: DurableToolCall,
    },
    ToolUpdated {
        tool: DurableToolCall,
    },
    ToolCompleted {
        tool: DurableToolCall,
    },
    /// Updates pending structured questions for an active run.
    QuestionsUpdated {
        questions: Vec<Question>,
    },
    /// Publishes or updates a first-class visual/rich artifact produced during the run.
    ArtifactPublished {
        artifact: RunArtifact,
    },
    StateChanged {
        state: DurableRunState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error_code: Option<String>,
        /// [`DurableRun::error_message`] of a run that failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error_message: Option<String>,
    },
    /// Authoritative full snapshot replacing client state when a cursor fell behind.
    Reset {
        run: Box<DurableRun>,
    },
    /// Authoritative final snapshot when a run reaches a terminal state.
    Terminal {
        run: Box<DurableRun>,
    },
}

/// One ordered Channel 1 stream event addressed by `(run_id, seq)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub run_id: String,
    pub seq: u64,
    pub kind: RunEventKind,
}

/// Typed control actions directed at an active run or session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SessionControlAction {
    Stop,
    ResolveApproval {
        call_id: String,
        decision_id: String,
        allow: bool,
        /// The person's decision by name (`accept`, `acceptForSession`,
        /// `decline`, `cancel`) for machines that offer more than allow/deny.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        decision: Option<String>,
    },
    Steer {
        text: String,
    },
    AnswerQuestion {
        request_id: String,
        answer: String,
    },
    ResolveQuestion {
        request_id: String,
        answers: Vec<QuestionAnswerEntry>,
        /// The person declined to answer.
        #[serde(default)]
        rejected: bool,
    },
    SetControls {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
    },
    SetVisibility {
        visibility: SessionVisibility,
    },
    Takeover,
    Retry,
}

/// A session-level command outside any one run, for machines whose Agent
/// engine keeps more of the session than its runs: which Agent runtimes the
/// machine has, a session prepared ahead of the first prompt, and the draft's
/// references staged on the machine. A machine that offers none answers
/// [`SessionPortErrorCode::Unsupported`].
#[derive(Clone, Debug)]
pub enum SessionCommand {
    /// Looks for the machine's Agent runtimes; `refresh` reads them again
    /// instead of answering from what the machine already knows.
    Discover { refresh: bool },
    /// Prepares the session ahead of the first prompt so it starts at once.
    Prepare,
    /// Reads the model connections (own keys, PuppyOne compute) again.
    RefreshModelConnections,
    /// Moves the chat to a new session on `model`, a model connection the
    /// current session cannot switch to.
    StartModelConnection { model: String },
    /// Stages files from outside the workspace as draft references.
    StageFiles { files: Vec<StageFile> },
    /// Adds files of the session's workspace as draft references.
    AddWorkspacePaths { paths: Vec<String> },
    /// Adds a dropped path the machine cannot stage (a folder) to the draft
    /// as text.
    AddPathText { text: String },
    RemoveReference { id: String },
    RetryReference { id: String },
    /// Reads the live display again after it fell behind the session.
    RetryDisplay,
    /// Stops reading the live display again on its own.
    PauseDisplay,
    /// Sends `prompt` again after the display of turn `turn_id` was lost.
    ContinueFromRecovery { turn_id: String, prompt: String },
    /// Opens the machine's own view of the Agent executions it runs.
    ManageExecutions,
}

/// What a [`SessionCommand`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionCommandOutcome {
    Done,
    /// The number of references a staging command added.
    Added(usize),
    /// Whether the machine took the command up (a session prepared, a
    /// continued turn sent).
    Accepted(bool),
}

/// Machine-readable error category returned by [`super::AgentSessionPort`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPortErrorCode {
    InvalidInput,
    PayloadTooLarge,
    Unauthorized,
    PermissionDenied,
    NotFound,
    Conflict,
    Unsupported,
    AppNotRunning,
    Unavailable,
    OutcomeUnknown,
    Internal,
}

/// Typed error surface shared by Local, remote computer, and Cloud Channel 1 adapters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPortError {
    pub code: SessionPortErrorCode,
    pub message: String,
    pub retryable: bool,
}

impl SessionPortError {
    pub fn new(code: SessionPortErrorCode, message: impl Into<String>, retryable: bool) -> Self {
        Self {
            code,
            message: message.into(),
            retryable,
        }
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new(SessionPortErrorCode::InvalidInput, message, false)
    }

    pub fn payload_too_large(message: impl Into<String>) -> Self {
        Self::new(SessionPortErrorCode::PayloadTooLarge, message, false)
    }

    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::new(SessionPortErrorCode::PermissionDenied, message, false)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(SessionPortErrorCode::NotFound, message, false)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(SessionPortErrorCode::Conflict, message, false)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(SessionPortErrorCode::Unsupported, message, false)
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(SessionPortErrorCode::Unavailable, message, true)
    }

    pub fn app_not_running() -> Self {
        Self::new(SessionPortErrorCode::AppNotRunning, "app_not_running", true)
    }

    pub fn outcome_unknown(message: impl Into<String>) -> Self {
        Self::new(SessionPortErrorCode::OutcomeUnknown, message, true)
    }
}

impl std::fmt::Display for SessionPortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for SessionPortError {}

/// One file input to stage as a draft reference over Channel 1.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StageReferenceInput {
    pub name: String,
    #[serde(default)]
    pub mime_type: String,
    /// Optional host-local path (used on local Unix socket when client and Server
    /// share the same filesystem).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Base64-encoded file bytes (portable across both local socket and SSH).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_base64: Option<String>,
}

/// Public, secret-free summary of one model connection configured on the Server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerModelConnectionInfo {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub source_kind: String,
    #[serde(default)]
    pub managed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default)]
    pub catalog_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

/// Public summary of the Server's PuppyOne managed compute wallet / account status.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerManagedComputeInfo {
    #[serde(default)]
    pub payments_enabled: bool,
    #[serde(default)]
    pub signed_in: bool,
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_micro_usd: Option<i64>,
    #[serde(default)]
    pub trial_credit_micro_usd: i64,
    #[serde(default)]
    pub pending: bool,
}

/// Snapshot of model connections and managed compute status read from the Server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelConnectionsRead {
    #[serde(default)]
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connections: Vec<ServerModelConnectionInfo>,
    #[serde(default)]
    pub managed: ServerManagedComputeInfo,
}

/// Provider account and local runtime inventory status read from the Server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderAccountStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_connections: Option<LocalConnectionsSnapshot>,
}

/// Lifecycle state of a background process or managed execution on the Server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackgroundProcessState {
    Starting,
    #[default]
    Running,
    Stopping,
    Exited,
    Failed,
    Killed,
}

/// Summary of one background process or managed execution on the Server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackgroundProcessInfo {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default)]
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default)]
    pub state: BackgroundProcessState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss_bytes: Option<u64>,
    #[serde(default)]
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

/// Incremental log / output chunk read from a Server background process.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackgroundProcessOutput {
    pub process_id: String,
    #[serde(default)]
    pub next_offset: u64,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub state: BackgroundProcessState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}
