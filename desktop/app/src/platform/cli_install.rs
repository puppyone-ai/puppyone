//! Use the CLI shipped with the signed app, independently of the user's PATH.
//! Recheck on launch for a newly installed Claude Code. The CLI remembers opt-outs.
pub(crate) fn on_launch() {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    std::thread::spawn(|| {
        use po_platform::platform::{build_identity, paths, process};
        if build_identity::current().channel == build_identity::Channel::Dev
            || std::env::var_os("PUPPYONE_RUST_DATA_DIR").is_some()
            || paths::isolated_server()
        {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        #[cfg(target_os = "macos")]
        {
            // Dragging the DMG to Applications has no installer hook.
            let app = match build_identity::current().channel {
                build_identity::Channel::Stable => "PuppyOne.app",
                build_identity::Channel::Internal => "PuppyOne Internal.app",
                _ => return,
            };
            let relative = format!("Applications/{app}/Contents/MacOS");
            if ![std::path::PathBuf::from("/"), paths::home_dir()]
                .iter()
                .any(|root| exe.parent() == Some(root.join(&relative).as_path()))
            {
                return;
            }
            if let Err(error) = po_platform::platform::cli_path::register() {
                po_platform::diagnosticln!("Unable to register PuppyOne CLI: {error}");
            }
        }
        let cli = exe.with_file_name(format!("puppyone{}", std::env::consts::EXE_SUFFIX));
        if !cli.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return;
        }
        let mut child = process::command(cli);
        process::hide_console_std(&mut child);
        match child.args(["skill", "ensure"]).output() {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                po_platform::diagnosticln!("PuppyOne Skill registration failed: {}", output.status)
            }
            Err(error) => po_platform::diagnosticln!("Unable to register PuppyOne Skill: {error}"),
        }
    });
}
