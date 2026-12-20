//! `ui/transcript`: the conversation view (`AgentTranscript`), its rows,
//! messages, steps, live tail, incremental list reconciliation, vertical rhythm,
//! and keyboard bindings.
mod activity;
mod activity_template;
mod assistant_message;
#[cfg(test)]
#[path = "../../../../../../../tests/regression/chat/component/po_app/ui/transcript/tests.rs"]
mod component_tests;
mod fade;
mod jump_latest;
mod live_tail;
mod message_footer;
mod message_layout;
mod parts;
#[cfg(all(test, target_os = "macos", feature = "perf-bench"))]
#[path = "../../../../../../../tests/performance/chat/bench/po_app/ui/transcript/tests/perf_bench.rs"]
mod perf_bench_tests;
mod scroll_state;
mod stream;
mod sync;
pub mod transcript_layout;
// Which rows a turn shows is core's; the layout and drawing are here.
pub use crate::features::chat_session::domain::transcript_rows;
/// The ported viewport anchors; product views keep their own scroll
/// position, so only the tests use them.
#[cfg(test)]
pub mod transcript_viewport;
mod turn_header;
mod unfold;
mod user_message;
mod view;

use gpui::{App, KeyBinding};

pub use view::{ChatMessageOrigin, TranscriptEvent, TranscriptInput, TranscriptView};

/// Binds keyboard shortcuts scoped to the `"AgentTranscript"` key context.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(
            "secondary-c",
            crate::ui::input::Copy,
            Some("AgentTranscript"),
        ),
        KeyBinding::new(
            "secondary-a",
            crate::ui::input::SelectAll,
            Some("AgentTranscript"),
        ),
        KeyBinding::new(
            "escape",
            gpui_kit::base::input::Escape,
            Some("AgentTranscript"),
        ),
    ]);
}
