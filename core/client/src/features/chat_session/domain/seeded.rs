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

/// The MIME type a dropped file's name implies.
pub fn mime_for(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or_default();
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "md" | "markdown" => "text/markdown",
        "txt" | "log" => "text/plain",
        "json" => "application/json",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        _ => "",
    }
}
