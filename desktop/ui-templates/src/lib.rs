//! Rust UI components shared by built-in styles and trusted developer windows.
pub mod areas;
mod author;
pub mod bundle;
pub mod package;
pub mod paint;
pub mod sidebar;
pub mod surface;
pub mod template_theme;
pub use template_theme as theme;
pub use po_theme::visuals;

#[cfg(test)]
extern crate self as po_ui_templates;
#[cfg(test)]
#[path = "../../../tests/regression/ui/unit/po_ui_templates/unit_tests.rs"]
mod unit_tests;

// A trusted Rust author runs twice during export. The app reads data only.
thread_local! {
    static DARK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The effective appearance at export time. Omit colors to inherit native ones.
pub fn is_dark() -> bool {
    DARK.get()
}

#[doc(hidden)]
pub fn for_appearance<T>(dark: bool, render: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            DARK.set(self.0);
        }
    }
    let _restore = Restore(DARK.replace(dark));
    render()
}

pub use puppyone_ui as ui;
#[cfg(feature = "legacy-packages")]
pub mod live;
pub mod native;
#[cfg(feature = "legacy-packages")]
mod signature;
#[cfg(feature = "legacy-packages")]
pub mod source;
