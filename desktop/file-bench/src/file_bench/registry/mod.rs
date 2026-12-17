//! The viewer registry: a port of `src/shared-ui/editor/registry`.
//!
//! ```text
//! formats            which format a file is (crate::formats, incl. RG-01 sniffing)
//! manifest.rs        what each preset viewer may do (presetViewerManifest.json)
//! admission.rs       stat-first admission, read-only large text & oversized cards (RG-02..RG-04)
//! request.rs         per-instance SurfaceRequest & DocumentContext (RG-10, RG-11)
//! actions.rs         typed HostCommand, PaneItemId & PaneSegmentId (RG-21)
//! contribution.rs    what a viewer implementation adds, validated against manifest
//! surface.rs         slim ViewerSurface + optional capability sub-traits (RG-20)
//! builtin.rs         the built-in contributions, in match order (the only list)
//! packs/             external Viewer Packs: manifests, routing, the host port
//! ```

pub mod actions;
pub mod admission;
mod builtin;
mod contribution;
mod manifest;
pub mod normalize;
pub mod packs;
pub mod request;
mod surface;

pub use actions::{HostCommand, MarkdownCommand, PaneItemId, PaneSegmentId};
pub use admission::{Admission, READ_ONLY_TEXT_MAX_BYTES};
pub use contribution::{
    EditorDocument, Presentation, PresetViewer, SourceKind, SurfaceFactory, ViewerImplementation,
    ViewerMatch,
};
pub use manifest::{Capability, Source, ViewerManifest, manifest};
pub use request::{AssetReader, DocumentAssets, DocumentContext, SurfaceInput, SurfaceRequest};
#[cfg(test)]
pub use surface::SpecialSurfaceProbe;
#[cfg(any(test, feature = "dev-capture", feature = "test-support"))]
pub use surface::SurfaceTestProbe;
pub use surface::{
    CompanionHistory, HtmlWindowTools, PaneEntries, ReadingStyle, SurfaceEvent, SurfaceEvents, SurfaceHistory,
    SurfaceHtmlJsError, SurfaceHtmlToolAction, SurfaceHtmlToolEvent, SurfaceHtmlToolMode,
    SurfaceHtmlToolSnapshot, ViewerSurface,
};

use crate::formats::{self, FileFormat};
use std::{collections::HashSet, sync::OnceLock};

/// An immutable, order-preserving registry with one honest fallback
/// (`createPresetViewerRegistry`).
pub struct ViewerRegistry {
    contributions: Vec<PresetViewer>,
    fallback: PresetViewer,
}

impl ViewerRegistry {
    pub fn new(
        contributions: Vec<ViewerImplementation>,
        fallback: ViewerImplementation,
        manifest: &'static ViewerManifest,
    ) -> Result<Self, String> {
        let contributions = contributions
            .into_iter()
            .map(|c| PresetViewer::define(c, manifest))
            .collect::<Result<Vec<_>, _>>()?;
        let fallback = PresetViewer::define(fallback, manifest)?;
        let mut ids = HashSet::new();
        for viewer in contributions.iter().chain([&fallback]) {
            if !ids.insert(viewer.id) {
                return Err(format!(
                    "Preset viewer id {} is registered more than once.",
                    viewer.id
                ));
            }
        }
        if fallback.id != manifest.fallback_viewer_id {
            return Err(format!(
                "The preset viewer fallback must be {}.",
                manifest.fallback_viewer_id
            ));
        }
        // `assertCompletePresetViewerRegistry`.
        let missing: Vec<&str> = manifest
            .viewers
            .iter()
            .map(|v| v.id.as_str())
            .filter(|id| !ids.contains(id))
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "Preset viewer manifest has no implementation for: {}.",
                missing.join(", ")
            ));
        }
        Ok(Self {
            contributions,
            fallback,
        })
    }
    #[cfg(test)]
    pub fn fallback(&self) -> &PresetViewer {
        &self.fallback
    }
    pub fn resolve(&self, m: &ViewerMatch) -> &PresetViewer {
        self.contributions
            .iter()
            .find(|viewer| viewer.matches(m))
            .unwrap_or(&self.fallback)
    }
}

/// The registry this build ships (`PRESET_VIEWER_REGISTRY`).
pub fn registry() -> &'static ViewerRegistry {
    static REGISTRY: OnceLock<ViewerRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        ViewerRegistry::new(builtin::contributions(), builtin::fallback(), manifest())
            .expect("the built-in viewer registry is complete and valid")
    })
}

/// A document's viewer, format and concrete extension.
pub struct Resolved {
    pub viewer: &'static PresetViewer,
    pub format: &'static FileFormat,
    pub resolved_extension: Option<String>,
}
impl Resolved {
    pub fn view_match<'a>(&'a self, document: &'a EditorDocument) -> ViewerMatch<'a> {
        ViewerMatch {
            document,
            format: self.format,
        }
    }
}

/// `resolveEditorViewer` by name and optional MIME.
pub fn resolve(document: &EditorDocument) -> Resolved {
    resolve_with_head(document, None)
}

/// `resolveEditorViewer` with bounded head-byte content sniffing when name and
/// MIME resolve to `unknown` (`RG-01`).
///
/// Known extensions are never overridden by sniffing, and sniffing never
/// selects content-executing viewers (`html-artifact`, `app-preview`).
pub fn resolve_with_head(document: &EditorDocument, head: Option<&[u8]>) -> Resolved {
    let format_path = if document.path.is_empty() {
        &document.name
    } else {
        &document.path
    };
    let format = formats::resolve_with_sniff(Some(format_path), document.mime.as_deref(), head);
    resolve_with_format(document, format)
}

/// Resolves a viewer using a pre-computed [`FileFormat`] (e.g. a sniffed format
/// delivered on [`DocumentContext`]).
pub fn resolve_with_format(document: &EditorDocument, format: &'static FileFormat) -> Resolved {
    let resolved_extension =
        formats::resolved_extension(Some(&document.name), document.mime.as_deref(), format);
    let m = ViewerMatch { document, format };
    Resolved {
        viewer: registry().resolve(&m),
        format,
        resolved_extension,
    }
}

/// Returns the canonical `resourcePolicy.maxSourceBytes` declared in
/// `preset-viewers.json` for `viewer_id` (`RG-04`).
pub fn viewer_budget(viewer_id: &str) -> u64 {
    manifest()
        .definition(viewer_id)
        .map(|def| def.resource_policy.max_source_bytes)
        .unwrap_or(0)
}

/// The resolved viewer's `resourcePolicy.maxSourceBytes` for `path`.
pub fn source_budget(path: &str) -> u64 {
    resolve(&EditorDocument::local(path))
        .viewer
        .definition
        .resource_policy
        .max_source_bytes
}

/// `formatByteLimit`: whole GB / MB when exact, otherwise rounded-up MB / KB.
pub fn format_byte_limit(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes >= MB && bytes.is_multiple_of(MB) {
        format!("{} MB", bytes / MB)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// `getEditorSourceRequirement`: what the host reads to open a file.
pub fn source_requirement(path: &str) -> Source {
    resolve(&EditorDocument::local(path)).viewer.source()
}

#[cfg(test)]
#[path = "../../../../../tests/regression/editor/unit/po_file_bench/registry/mod.rs"]
mod unit_tests;

#[cfg(test)]
#[path = "../../../../../tests/regression/editor/integration/po_file_bench/registry/mod.rs"]
mod integration_tests;
