//! The drag-to-Applications DMG has no installer hook. Run only from a
//! published GUI bundle. No sudo, executable copies, or global shell changes.
use super::build_identity::Channel;
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

pub fn register() -> io::Result<()> {
    let home = super::paths::home_dir();
    let exe = std::env::current_exe()?;
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    let channel = super::build_identity::current().channel;
    let state = super::paths::data_dir();
    if !state.is_absolute() || channel == Channel::Dev {
        return Ok(());
    }
    let marker = state.join("cli-path-v1");
    if marker.try_exists()? {
        return Ok(());
    }
    if install(&home, &exe, &shell, channel)? {
        // A user who later removes the block should not have it restored on launch.
        std::fs::create_dir_all(&state)?;
        std::fs::File::create_new(marker)?;
    }
    Ok(())
}

fn install(home: &Path, exe: &Path, shell: &str, channel: Channel) -> io::Result<bool> {
    let app = match channel {
        Channel::Dev => return Ok(false),
        Channel::Stable => "PuppyOne.app",
        Channel::Internal => "PuppyOne Internal.app",
    };
    if !home.is_absolute() || !exe.with_file_name("puppyone").is_file() {
        return Ok(false);
    }
    // Only fixed literals can enter the profile, even for a home with shell metacharacters.
    let relative = format!("Applications/{app}/Contents/MacOS");
    let directory = Path::new("/").join(&relative);
    let bin = if exe.parent() == Some(directory.as_path()) {
        format!("/{relative}")
    } else if exe.parent() == Some(home.join(&relative).as_path()) {
        format!("$HOME/{relative}")
    } else {
        return Ok(false);
    };
    let profile = match shell.rsplit('/').next() {
        Some("zsh") => home.join(".zshrc"),
        Some("bash") => [".bash_profile", ".bash_login", ".profile"]
            .iter()
            .map(|p| home.join(p))
            .find(|p| p.exists())
            .unwrap_or_else(|| home.join(".bash_profile")),
        _ => return Ok(false),
    };
    // The block stays inert after dragging the app to Trash. Keep existing
    // tools (including an npm installation) ahead of the bundled executable.
    let block = format!(
        r#"
# PuppyOne CLI ({bin})
if [ -x "{bin}/puppyone" ]; then
  case ":$PATH:" in
    *":{bin}:"*) ;;
    *) export PATH="${{PATH:+$PATH:}}{bin}" ;;
  esac
fi
# End PuppyOne CLI
"#
    );
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(profile)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.len() > 1024 * 1024 {
        return Err(io::Error::other("Unexpected shell profile"));
    }
    file.try_lock().map_err(io::Error::from)?;
    let mut content = String::new();
    file.read_to_string(&mut content)?;
    if !content.contains(&format!("# PuppyOne CLI ({bin})")) {
        file.write_all(block.as_bytes())?;
    }
    Ok(true)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/integration/po_platform/cli_path.rs"]
mod integration_tests;
