//! Three product text presets; no editor content, window or storage dependency.
//! Metrics mirror `TYPOGRAPHY_SCALE_METRICS` in `src/features/typography/fontCatalog.ts`.
pub mod fonts;
pub use po_contracts::ui_preferences::{
    EditorType, HeaderType, Metrics, RightType, Scale, SidebarType, UiType,
};
