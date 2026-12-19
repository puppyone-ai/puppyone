//! GPUI thread projection, changed atomically alongside the existing palette.
//! Renderers copy only the group they need. No lookups by style ID.
use po_theme::visuals::*;
use std::{cell::RefCell, sync::LazyLock};

pub fn default_values(dark: bool) -> ResolvedVisuals {
    static LIGHT: LazyLock<ResolvedVisuals> = LazyLock::new(|| ResolvedVisuals::for_mode(false));
    static DARK: LazyLock<ResolvedVisuals> = LazyLock::new(|| ResolvedVisuals::for_mode(true));
    if dark { DARK.clone() } else { LIGHT.clone() }
}

thread_local! {static ACTIVE: RefCell<ResolvedVisuals> = RefCell::new(default_values(false));}
thread_local! {static DARK: std::cell::Cell<bool> = const {std::cell::Cell::new(false)}; }
pub fn in_mode<R>(dark: bool, read: impl FnOnce(&Visuals) -> R) -> R {
    if DARK.get() == dark {
        ACTIVE.with_borrow(|v| read(v))
    } else {
        read(&default_values(dark))
    }
}
pub(crate) fn activate(dark: bool, values: ResolvedVisuals) {
    DARK.set(dark);
    ACTIVE.set(values);
}
pub(super) fn typography() -> &'static [Metrics; 3] {
    ACTIVE.with_borrow(|v| v.typography)
}
#[inline]
pub fn conversation() -> Option<ConversationType> {
    if !super::COMPACT_AGENT_TYPE.get() {
        return None;
    }
    ACTIVE.with_borrow(|v| {
        v.conversation
            .as_ref()
            .map(|tiers| tiers[super::scale().index()])
    })
}
#[inline]
pub fn spacing() -> Spacing {
    ACTIVE.with_borrow(|v| v.spacing)
}
#[inline]
pub fn corners() -> Corners {
    ACTIVE.with_borrow(|v| v.corners)
}
#[inline]
pub fn labels() -> Labels {
    ACTIVE.with_borrow(|v| v.labels)
}
#[inline]
pub fn lines() -> Lines {
    ACTIVE.with_borrow(|v| v.lines)
}
#[inline]
pub fn chat() -> Chat {
    ACTIVE.with_borrow(|v| v.chat)
}
#[inline]
pub fn tools() -> Tools {
    ACTIVE.with_borrow(|v| v.tools)
}
#[inline]
pub fn attachments() -> Attachments {
    ACTIVE.with_borrow(|v| v.attachments)
}
#[inline]
pub fn marks() -> MachineMarks {
    ACTIVE.with_borrow(|v| v.marks)
}
#[inline]
pub fn tints() -> Tints {
    ACTIVE.with_borrow(|v| v.tints)
}
#[inline]
pub fn sidebar() -> Sidebar {
    ACTIVE.with_borrow(|v| v.sidebar)
}
#[inline]
pub fn bench() -> Bench {
    ACTIVE.with_borrow(|v| v.bench)
}
#[inline]
pub fn files() -> Files {
    ACTIVE.with_borrow(|v| v.files)
}
#[inline]
pub fn screen() -> Screen {
    ACTIVE.with_borrow(|v| v.screen)
}
#[inline]
pub fn terminal() -> Terminal {
    ACTIVE.with_borrow(|v| v.terminal)
}
#[inline]
pub fn controls() -> Controls {
    ACTIVE.with_borrow(|v| v.controls)
}
#[inline]
pub fn indicators() -> Indicators {
    ACTIVE.with_borrow(|v| v.indicators)
}

pub fn drawer() -> DrawerVisuals {
    ACTIVE.with_borrow(|v| v.drawer)
}
#[inline]
pub fn components() -> ComponentStyles {
    ACTIVE.with_borrow(|v| v.components)
}

/// A neutral editor subtree may measure, prepaint and paint interleaved
/// with an Agent window. Restore the enclosing frame, including on panic.
pub(crate) fn with_neutral<R>(f: impl FnOnce() -> R) -> R {
    struct Restore(bool, Option<ResolvedVisuals>);
    impl Drop for Restore {
        fn drop(&mut self) {
            activate(self.0, self.1.take().unwrap());
        }
    }
    let _restore = Restore(
        DARK.replace(false),
        Some(ACTIVE.replace(default_values(false))),
    );
    f()
}
