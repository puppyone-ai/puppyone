//! `domain/agent-tool-input.ts`: a tool's arguments as the provider sent
//! them, and the purpose and target it recorded for the call. The event is
//! never changed; arguments sent as JSON text are only read.
use crate::agent::contract::dto::{ActivityFields, ArgumentsRecord, RecordRef};
use crate::text;
use regex::Regex;
use std::sync::LazyLock;

/// `inputForActivity(activity)`: `detail.input ?? detail.arguments`, structured
/// or decoded from a completed JSON string.
pub fn input_for_activity<A: ActivityFields + ?Sized>(activity: &A) -> ArgumentsRecord<'_> {
    let detail = activity.detail().view();
    detail
        .arguments("input")
        .or_else(|| detail.arguments("arguments"))
        .unwrap_or_else(|| ArgumentsRecord::InPlace(RecordRef::empty()))
}

/// `purposeForActivity(activity)`: what the Agent said the call is for.
pub fn purpose_for_activity<A: ActivityFields + ?Sized>(activity: &A) -> String {
    let input = input_for_activity(activity);
    let input = input.view();
    let detail = activity.detail().view();
    first_summary(&[
        (input, "title"),
        (input, "description"),
        (detail, "description"),
    ])
}

/// `genericToolSummary(activity)`: the purpose, else the most telling
/// target among the call's arguments.
pub fn generic_tool_summary<A: ActivityFields + ?Sized>(activity: &A) -> String {
    let purpose = purpose_for_activity(activity);
    if !purpose.is_empty() {
        return purpose;
    }
    let input = input_for_activity(activity);
    let input = input.view();
    let detail = activity.detail().view();
    first_summary(&[
        (input, "objective"),
        (input, "task"),
        (input, "task_name"),
        (input, "question"),
        (input, "command"),
        (input, "cmd"),
        (input, "queries"),
        (input, "query"),
        (detail, "query"),
        (input, "pattern"),
        (input, "url"),
        (input, "uri"),
        (detail, "url"),
        (input, "file_path"),
        (input, "path"),
        (detail, "path"),
        (input, "target"),
        (input, "action"),
    ])
}

/// `informativeToolLabel(activity)`: the provider's label, unless it only
/// names a generic tool or command.
pub fn informative_tool_label<A: ActivityFields + ?Sized>(activity: &A) -> String {
    static GENERIC: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:tool|mcp(?::\s*tool)?|command|bash|shell|run command|tool activity)$")
            .expect("generic label")
    });
    let label = text::trim(activity.label());
    if GENERIC.is_match(label) {
        String::new()
    } else {
        label.to_string()
    }
}

/// `firstSummary(...values)`: the first non-blank text (a list of texts
/// reads as its first eight, comma-separated), as one line of at most 512
/// UTF-16 units.
fn first_summary(values: &[(RecordRef<'_>, &str)]) -> String {
    static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").expect("space"));
    values
        .iter()
        .find_map(|(record, key)| {
            let value = match record.texts(key) {
                Some(list) => list.iter().take(8).copied().collect::<Vec<_>>().join(", "),
                None => record.text(key)?.to_string(),
            };
            (!text::trim(&value).is_empty()).then(|| {
                let head = text::head16(&value, 512);
                text::trim(&SPACE.replace_all(head, " ")).to_string()
            })
        })
        .unwrap_or_default()
}
