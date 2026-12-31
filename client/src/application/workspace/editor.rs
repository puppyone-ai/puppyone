//! A working copy gets one policy derived from the format registry, the
//! workspace's declared dialect and its provider's UTF-8 byte budget.
use super::{Document, Workspace};
use po_contracts::formats::{self, markdown::MarkdownDialect};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileEditorKind {
    Preview,
    Markdown,
    Csv,
    Tsv,
    Text,
}

/// Native editors operate on decoded UTF-8 with normalized line endings.
/// Providers still check the actual persisted encoding and document revision.
pub(super) fn accepts_text(text: &str, max_bytes: usize) -> bool {
    text.len() <= max_bytes && !text.contains(['\0', '\r'])
}

#[derive(Clone, Copy, Debug)]
pub struct MobileEditor {
    kind: FileEditorKind,
    max_bytes: usize,
}

impl Workspace {
    pub fn mobile_editor(&self, path: &str) -> MobileEditor {
        use FileEditorKind::*;
        let name = path.rsplit('/').next().unwrap_or(path);
        let format = formats::of(name);
        let kind = if !format.is_known() || !format.editable || !format.is_text_like() {
            Preview
        } else {
            match (format.default_viewer.as_str(), format.id.as_str()) {
                ("markdown-editor", _)
                    if MarkdownDialect::resolve(name, self.markdown_dialect()).dialect
                        == MarkdownDialect::PuppyGfm =>
                {
                    Markdown
                }
                ("csv-table", "csv") => Csv,
                ("csv-table", "tsv") => Tsv,
                ("monaco-code", "jupyter") => Preview,
                ("plain-text" | "monaco-code", _) => Text,
                _ => Preview,
            }
        };
        let budget = match kind {
            Preview => 0,
            Markdown => 128 * 1024,
            Csv | Tsv => 512 * 1024,
            Text => 1024 * 1024,
        };
        MobileEditor {
            kind,
            max_bytes: budget.min(self.text_limit()),
        }
    }
}

impl MobileEditor {
    pub fn kind(self) -> FileEditorKind {
        self.kind
    }

    pub fn max_bytes(self) -> usize {
        self.max_bytes
    }

    pub fn accepts(self, text: &str) -> bool {
        self.kind != FileEditorKind::Preview && accepts_text(text, self.max_bytes)
    }

    pub fn read_only_reason(self, doc: &Document, writable: bool) -> Option<&'static str> {
        if self.kind == FileEditorKind::Preview {
            return Some("Preview only for this file type.");
        }
        if !writable {
            return Some("You have read-only access to this file.");
        }
        if let Some(reason) = doc.readonly_reason() {
            return Some(reason);
        }
        if doc.text.len() > self.max_bytes {
            return Some("This file is too large to edit on this device.");
        }
        (!self.accepts(&doc.text)).then_some("This text encoding is read-only.")
    }
}
