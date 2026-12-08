//! The built-in viewer contributions in match order
//! (`builtinViewerContributions.ts`) — the only list of them. Matching is the
//! product's; each viewer's surface lives in `file_bench::viewers`.
//!
//! Every built-in viewer has a native surface; `Unavailable` remains for
//! contributions without one.
use super::contribution::{
    Presentation::Native, Profile, ProviderPolicy, SemanticInput, ViewerImplementation, ViewerMatch,
};
use crate::file_bench::viewers::{
    app_preview, code, csv, database, html, image, media, office, pdf, placeholder, structured,
    markdown, whiteboard,
};

fn yes(_: &ViewerMatch, _: &str) -> bool {
    true
}
fn kind(m: &ViewerMatch, kind: &str) -> bool {
    m.document.kind == kind
}
fn viewer(m: &ViewerMatch, viewer: &str) -> bool {
    m.format.default_viewer == viewer
}

pub fn contributions() -> Vec<ViewerImplementation> {
    vec![
        ViewerImplementation {
            id: "context-map",
            policy: None,
            matches: |m| m.format.id == "context-map",
            editable: Some(yes),
            presentation: Native(structured::open_context_map),
        },
        ViewerImplementation {
            id: "app-preview",
            policy: None,
            matches: |m| kind(m, "app") || viewer(m, "app-preview"),
            editable: None,
            presentation: Native(app_preview::open),
        },
        ViewerImplementation {
            id: "markdown",
            policy: Some(ProviderPolicy {
                profile: Profile::EditableDocument,
                source_toggle: true,
                semantic_inputs: &[SemanticInput::LinkGraph, SemanticInput::AssetResolver],
                document_directory: false,
            }),
            matches: |m| kind(m, "markdown") || viewer(m, "markdown-editor"),
            editable: Some(yes),
            presentation: Native(markdown::open_markdown),
        },
        ViewerImplementation {
            id: "puppyflow",
            policy: None,
            matches: |m| m.format.id == "puppyflow",
            editable: Some(yes),
            presentation: Native(structured::open_puppyflow),
        },
        ViewerImplementation {
            id: "excalidraw",
            policy: Some(ProviderPolicy {
                profile: Profile::EditableDocument,
                source_toggle: true,
                semantic_inputs: &[SemanticInput::AssetResolver],
                document_directory: true,
            }),
            matches: |m| m.format.id == "excalidraw",
            editable: Some(yes),
            presentation: Native(whiteboard::open),
        },
        ViewerImplementation {
            id: "json",
            policy: None,
            matches: |m| kind(m, "json") || m.format.id == "json" || m.format.id == "jsonl",
            editable: Some(yes),
            presentation: Native(code::open),
        },
        ViewerImplementation {
            id: "csv-table",
            policy: None,
            matches: |m| viewer(m, "csv-table"),
            editable: Some(yes),
            presentation: Native(csv::open),
        },
        ViewerImplementation {
            id: "html-artifact",
            policy: Some(ProviderPolicy {
                profile: Profile::EditableDocument,
                source_toggle: true,
                semantic_inputs: &[],
                document_directory: true,
            }),
            matches: |m| kind(m, "html") || viewer(m, "html-artifact"),
            editable: Some(yes),
            presentation: Native(html::open),
        },
        ViewerImplementation {
            id: "image-preview",
            policy: None,
            matches: |m| kind(m, "image") || viewer(m, "image-preview"),
            editable: None,
            presentation: Native(image::open),
        },
        ViewerImplementation {
            id: "pdf-preview",
            policy: None,
            matches: |m| kind(m, "pdf") || viewer(m, "pdf-preview"),
            editable: None,
            presentation: Native(pdf::open),
        },
        ViewerImplementation {
            id: "database-preview",
            policy: None,
            matches: |m| viewer(m, "database-preview"),
            editable: None,
            presentation: Native(database::open),
        },
        ViewerImplementation {
            id: "office-preview",
            policy: None,
            matches: |m| viewer(m, "office-preview"),
            editable: None,
            presentation: Native(office::open),
        },
        ViewerImplementation {
            id: "audio-preview",
            policy: None,
            matches: |m| kind(m, "audio") || viewer(m, "audio-preview"),
            editable: None,
            presentation: Native(media::open_audio),
        },
        ViewerImplementation {
            id: "video-preview",
            policy: None,
            matches: |m| kind(m, "video") || viewer(m, "video-preview"),
            editable: None,
            presentation: Native(media::open_video),
        },
        ViewerImplementation {
            id: "text",
            policy: None,
            matches: |m| {
                kind(m, "code")
                    || kind(m, "text")
                    || viewer(m, "plain-text")
                    || viewer(m, "monaco-code")
            },
            editable: Some(yes),
            presentation: Native(code::open),
        },
    ]
}

/// `fallbackViewerContribution`: every document has an honest surface.
pub fn fallback() -> ViewerImplementation {
    ViewerImplementation {
        id: "document-placeholder",
        policy: None,
        matches: |_| true,
        editable: None,
        presentation: Native(placeholder::open_binary),
    }
}
