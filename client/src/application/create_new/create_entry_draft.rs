//! Pure translation of normalizeCreateEntryName and the creation draft.
use super::create_entry_menu_registry::Entry;
/// Errors are product catalog keys (`workspace.node.error.*`); the dialog
/// owns presentation.
pub fn normalize_name(kind: Entry, input: &str) -> Result<String, &'static str> {
    let name = input.trim();
    if name.is_empty() {
        return Err("workspace.node.error.nameRequired");
    }
    if name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return Err("workspace.node.error.nameInvalid");
    }
    let lower = name.to_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e);
    let valid = match kind {
        Entry::Folder => true,
        Entry::Markdown => matches!(ext, Some("md" | "markdown" | "mdx")),
        Entry::Csv => matches!(ext, Some("csv" | "tsv")),
        Entry::Html => matches!(ext, Some("htm" | "html" | "xhtml")),
        Entry::Json => matches!(ext, Some("json" | "jsonl")),
        Entry::Whiteboard => lower.ends_with(".excalidraw") || lower.ends_with(".excalidraw.json"),
        Entry::Text => ext.is_some(),
        _ => lower.ends_with(kind.extension()),
    };
    Ok(if valid {
        name.into()
    } else {
        format!("{name}{}", kind.extension())
    })
}
#[cfg(test)]
#[path = "../../../../tests/regression/workspace/unit/po_client/application/create_new/create_entry_draft.rs"]
mod unit_tests;
