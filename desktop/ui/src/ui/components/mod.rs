//! PuppyOne component library: the product's presentation over GPUI Kit's
//! headless behaviour (`gpui-base`).
//!
//! Every component is a `RenderOnce` struct with a builder API, Kit's state
//! traits where they apply (`Selectable`, `Disableable`, `Sizable`), `Styled`
//! for the occasional layout override, and colours from the active
//! [`Appearance`](crate::ui::appearance::Appearance). Feature code composes
//! these; it does not draw controls of its own.
mod agent_presence;
mod button;
mod checkbox;
mod computer_mark;
mod dialog;
mod file_tile_icon;
mod folder_icon;
mod hint;
mod icon;
mod layer;
mod machine_mark;
mod menu;
mod notice;
mod popover;
mod qr_code;
mod resize_handle;
mod segmented;
mod select;
mod settings;
mod sidebar;
mod sidebar_status;
mod spinner;
mod split_card;
mod stepper;
mod surface;
mod switch;
mod tooltip;

pub use agent_presence::{AgentChangedMark, FilePresence, PresenceVariant};
pub use button::{Button, ButtonVariant, IconButton};
pub use checkbox::{native_checkbox, tinted_checkbox};
pub use computer_mark::{
    BANNER_COLOR_NONE, COMPUTER_COLORS, ComputerBanner, ComputerIdentity, ComputerMark,
    ComputerShape, computer_color_label_key,
};
pub use dialog::Dialog;
pub(crate) use file_tile_icon::file_tile_svg;
pub use file_tile_icon::{FileTileIcon, TileBadgeStyle, TileMotionMap, TilePose, spin_period_secs};
pub use folder_icon::{
    FOLDER_HOME_GRID_SIZE, FOLDER_HOME_LIST_SIZE, FOLDER_MINI_SIZE, FOLDER_TILE_SIZE,
    FOLDER_TINY_SIZE, FolderIcon, FolderStyle, FolderTone,
};
pub use hint::bind as bind_hints;
pub use icon::{FileIcon, Icon, ProductIcon};
pub use layer::{cover, covering};
pub use menu::{Menu, MenuItem, MenuVariant, bind_keys as bind_menu_keys};
pub use notice::{FloatingNotice, NoticeAction, NoticePlacement, NoticeStack, NoticeTone};
pub use popover::{AnchoredMenu, Dismiss, PopoverMenu};
pub use qr_code::QrCode;
pub use resize_handle::ResizeHandle;
pub use segmented::{Segment, SegmentLayout, SegmentedControl};
pub use select::{Select, SelectOption};
pub use settings::{
    MutedRow, SettingRow, SettingsCategory, SettingsCategoryList, SettingsChange, SettingsList,
    SettingsNote, SettingsSection, SettingsSubsection, ValueRow,
};
pub use sidebar::{
    RowActionButton, RowVariant, SectionHeader, SidebarGroup, SidebarRow, selected_gradient,
};
pub use sidebar_status::{SidebarStatusKind, SidebarStatusMark};
pub use machine_mark::{MachineMark, MachineMarkSize, MachinePlanBadge, PersonMark};
pub use spinner::Spinner;
pub use split_card::SplitDropCard;
pub use stepper::Stepper;
pub use surface::{
    SurfaceCorners, SurfaceElevation, SurfaceFrame, SurfaceStyledExt, SurfaceVariant, inner_radius,
};
pub use switch::Switch;
pub use tooltip::{overflow_tooltip, text_exceeds_width, tooltip, tooltip_with_shortcut};
