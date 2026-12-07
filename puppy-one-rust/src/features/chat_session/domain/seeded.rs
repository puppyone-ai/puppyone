//! Pre-staged launcher handoff payload (`SeededSubmission`) shared between
//! the L1 launcher stage and [`crate::features::chat_session::UnifiedChatConversation`].
use std::path::PathBuf;
use std::sync::Arc;

/// One pre-staged launcher attachment handed off to a freshly created chat tab.
#[derive(Clone, Debug)]
pub enum SeededAttachment {
    WorkspacePath {
        path: PathBuf,
        relative_path: String,
    },
    ExternalFile {
        path: PathBuf,
        display_name: String,
        mime: String,
    },
    PastedImage {
        name: String,
        mime: String,
        bytes: Arc<Vec<u8>>,
    },
}

/// Ordered piece of a seeded prompt preserving exact inline `@mention` placement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeededPromptSegment {
    Text(String),
    /// Index into [`SeededSubmission::attachments`].
    Mention(usize),
}

/// Initial prompt + pre-staged attachments handed off from the L1 launcher into
/// a newly created chat conversation.
#[derive(Clone, Debug, Default)]
pub struct SeededSubmission {
    pub text: String,
    pub segments: Vec<SeededPromptSegment>,
    pub attachments: Vec<SeededAttachment>,
}
