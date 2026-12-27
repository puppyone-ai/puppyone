//! Windows registers PATH in NSIS. The macOS drag-install needs a GUI launch.
pub(crate) fn on_launch() {
    #[cfg(target_os = "macos")]
    std::thread::spawn(|| {
        if let Err(error) = po_platform::platform::cli_path::register() {
            po_platform::diagnosticln!("Unable to register PuppyOne CLI: {error}");
        }
    });
}
