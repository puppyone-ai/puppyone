//! Local file controls. Remote reads and writes use the shared cap-std
//! file protocol and recheck the same registry for every operation.
mod platform;
mod service;
use po_workspace::workspace::hosts::process::FilesModule;

pub fn module() -> FilesModule {
    FilesModule {
        available: platform::available,
        control: service::control,
    }
}
