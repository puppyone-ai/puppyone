//! Visual chrome, layout motion, vector glyphs, and hardware monitor toolbar
//! for [`super::CloudScreen`].
pub(super) mod glyph;
pub(super) mod motion;
pub(super) mod reveal;
pub(super) mod stage;
pub(super) mod toolbar;

pub use stage::ScreenState;
