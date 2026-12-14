//! FileBench format viewers (`file_bench::viewers`): one self-contained directory
//! per file format implementing `ViewerSurface` (`registry::builtin`).
pub mod app_preview;
pub mod code;
pub mod csv;
pub mod database;
pub mod external;
pub mod html;
pub mod image;
pub mod markdown;
pub mod media;
pub mod office;
pub mod pdf;
pub mod placeholder;
pub mod source_split;
pub mod structured;
pub mod web;
pub mod whiteboard;
pub mod workspace_port;
