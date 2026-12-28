//! Desktop application icon contract and macOS development bundle adapter
//! (`shared/desktop/app-icon-contract.mjs` + `electron/main/app-icon.mjs`).
//!
//! Installed bundles use their stamped `icon.icns` (`CFBundleIconFile`).
//! Unstamped development binaries (`target/{debug,release}/puppy-one-rust`)
//! materialize a lightweight `.app` wrapper alongside the Cargo binary and
//! apply the GPUI Blue-`D` development Dock icon (`puppy-app-image-gpui-dev.png`).

#[cfg(target_os = "macos")]
use super::application_identity;
use super::build_identity::Channel;
#[cfg(target_os = "macos")]
use std::path::Path;

pub const MACOS_APP_ICON_FILENAME: &str = "icon.icns";

/// Source PNG relative to `assets/release/` (`resolveDesktopAppIcon`).
pub const fn channel_icon_source(channel: Channel) -> &'static str {
    match channel {
        Channel::Dev => "puppy-app-image-gpui-dev.png",
        Channel::Internal | Channel::Stable => "puppy-app-image.png",
    }
}

#[cfg(target_os = "macos")]
const DEV_APP_ICON_PNG: &[u8] =
    include_bytes!("../../../../../assets/release/puppy-app-image-gpui-dev.png");

/// When an unstamped development binary is launched directly out of Cargo's
/// `target/{debug,release}/puppy-one-rust`, materialize `<app_name>.app` beside
/// it and `exec` in-place so macOS Dock, `Cmd+Tab`, and Mission Control display
/// `app_name` and the PuppyOne Blue-`D` icon rather than `puppy-one-rust`.
pub fn reexec_in_development_bundle(app_name: &str) {
    #[cfg(target_os = "macos")]
    {
        if std::env::var_os("PUPPYONE_NO_DEV_BUNDLE").is_some()
            || std::env::var_os("PUPPYONE_DEV_BUNDLED").is_some()
        {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        if exe.file_name().and_then(|n| n.to_str()) != Some("puppy-one-rust") {
            return;
        }
        let Some(profile_dir) = exe.parent() else {
            return;
        };
        let in_cargo_target = profile_dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| matches!(n, "debug" | "release"))
            && profile_dir
                .parent()
                .and_then(|t| t.file_name())
                .is_some_and(|n| n == "target");
        if !in_cargo_target {
            return;
        }
        let bundled_exe = match development_executable(profile_dir, &exe, app_name) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(error) => {
                eprintln!("Could not refresh signed development bundle: {error}");
                std::process::exit(1);
            }
        };
        use std::os::unix::process::CommandExt as _;
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let error = crate::platform::process::command(&bundled_exe)
            .args(args)
            .env("PUPPYONE_DEV_BUNDLED", "1")
            .exec();
        eprintln!("Could not launch {}: {error}", bundled_exe.display());
        std::process::exit(1);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app_name;
    }
}

/// Applies the development process name and Blue-`D` PuppyOne Dock icon for
/// unpackaged builds (`setDevelopmentDockIcon` in `electron/main/app-icon.mjs`).
pub fn set_development_dock_icon(app_name: &str, packaged: bool) {
    #[cfg(target_os = "macos")]
    {
        if packaged {
            return;
        }
        set_macos_process_name(app_name);
        if let Some(mtm) = objc2::MainThreadMarker::new()
            && let Some(icon) = decode_dev_dock_icon()
        {
            let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            // SAFETY: `app` is the main-thread singleton and `icon` is a valid retained `NSImage`.
            unsafe {
                let _: () = objc2::msg_send![&*app, setApplicationIconImage: &*icon];
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app_name, packaged);
    }
}

#[cfg(target_os = "macos")]
fn set_macos_process_name(app_name: &str) {
    use objc2::{class, msg_send, runtime::AnyObject};
    use objc2_foundation::NSString;
    let ns_name = NSString::from_str(app_name);
    // SAFETY: `NSProcessInfo.processInfo` is thread-safe and accepts an `NSString`.
    unsafe {
        let info: *mut AnyObject = msg_send![class!(NSProcessInfo), processInfo];
        if !info.is_null() {
            let _: () = msg_send![info, setProcessName: &*ns_name];
        }
    }
}

#[cfg(target_os = "macos")]
fn decode_dev_dock_icon() -> Option<objc2::rc::Retained<objc2_app_kit::NSImage>> {
    use objc2::{AnyThread as _, class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::NSImage;
    // SAFETY: `DEV_APP_ICON_PNG` is static valid PNG data; `NSData` wraps the slice for `initWithData:`.
    unsafe {
        let data: *mut AnyObject = msg_send![
            class!(NSData),
            dataWithBytes: DEV_APP_ICON_PNG.as_ptr().cast::<std::ffi::c_void>(),
            length: DEV_APP_ICON_PNG.len(),
        ];
        if data.is_null() {
            return None;
        }
        let image: Option<Retained<NSImage>> = msg_send![NSImage::alloc(), initWithData: data];
        image
    }
}

#[cfg(target_os = "macos")]
fn development_executable(
    profile_dir: &Path,
    exe: &Path,
    app_name: &str,
) -> std::io::Result<Option<std::path::PathBuf>> {
    let bundle_name: String = app_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '[' | ']' | '.'))
        .collect();
    let bundle_name = bundle_name.trim();
    if bundle_name.is_empty() {
        return Ok(None);
    }
    let app_dir = profile_dir.join(format!("{bundle_name}.app"));
    let contents = app_dir.join("Contents");
    // Never replace a signed wrapper with a hard link to Cargo's ad-hoc
    // executable. That changes the identity macOS checks on the next launch.
    if contents.join("_CodeSignature/CodeResources").try_exists()? {
        let root = profile_dir
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| std::io::Error::other("missing development workspace"))?;
        let result = crate::platform::process::command("/usr/bin/python3")
            .args(["-I", "-B"])
            .arg(root.join("tools/sign-macos-dev.py"))
            .arg("--ensure")
            .arg(&app_dir)
            .status()?;
        if !result.success() {
            return Err(std::io::Error::other(format!(
                "{} ({result})",
                app_dir.display()
            )));
        }
        return Ok(Some(contents.join("MacOS/puppy-one-rust")));
    }
    Ok(materialize_dev_bundle(
        profile_dir,
        exe,
        app_name,
        bundle_name,
        &contents,
    ))
}

#[cfg(target_os = "macos")]
fn materialize_dev_bundle(
    profile_dir: &Path,
    exe: &Path,
    app_name: &str,
    bundle_name: &str,
    contents: &Path,
) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::MetadataExt as _;
    let macos_dir = contents.join("MacOS");
    let resources_dir = contents.join("Resources");
    std::fs::create_dir_all(&macos_dir).ok()?;
    std::fs::create_dir_all(&resources_dir).ok()?;

    let bundled_exe = macos_dir.join("puppy-one-rust");
    let src_meta = std::fs::metadata(exe).ok()?;
    let needs_link = std::fs::metadata(&bundled_exe)
        .map(|dst| dst.ino() != src_meta.ino() || dst.len() != src_meta.len())
        .unwrap_or(true);
    if needs_link {
        let _ = std::fs::remove_file(&bundled_exe);
        std::fs::hard_link(exe, &bundled_exe)
            .or_else(|_| std::fs::copy(exe, &bundled_exe).map(|_| ()))
            .ok()?;
    }

    // Keep the dev wrapper in sync with cargo builds, including atomic replacements.
    let legacy = macos_dir.join("computer");
    if std::fs::read_link(&legacy).is_ok_and(|dest| dest == Path::new("../../../computer")) {
        let _ = std::fs::remove_file(legacy);
    }
    let cli = macos_dir.join("puppyone");
    if profile_dir.join("puppyone").is_file() && std::fs::symlink_metadata(&cli).is_err() {
        let _ = std::os::unix::fs::symlink(Path::new("../../../puppyone"), cli);
    }

    let cloud_link = resources_dir.join("desktop-cloud.json");
    if std::fs::symlink_metadata(&cloud_link).is_err() {
        let _ = std::os::unix::fs::symlink(Path::new("../../../desktop-cloud.json"), &cloud_link);
    }

    ensure_dev_bundle_icns(&resources_dir);

    let escaped_name = xml_escape(app_name);
    let version = env!("CARGO_PKG_VERSION");
    let bundle_id = application_identity::dev_wrapper_bundle_id(bundle_name);
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDisplayName</key>
    <string>{escaped_name}</string>
    <key>CFBundleExecutable</key>
    <string>puppy-one-rust</string>
    <key>CFBundleIconFile</key>
    <string>{MACOS_APP_ICON_FILENAME}</string>
    <key>CFBundleIdentifier</key>
    <string>{bundle_id}</string>
    <key>CFBundleName</key>
    <string>{escaped_name}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>{version}</string>
    <key>CFBundleVersion</key>
    <string>{version}</string>
    <key>NSScreenCaptureUsageDescription</key>
    <string>Find the iPhone Mirroring window on this Mac and show only that window in PuppyOne.</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
"#
    );
    let plist_path = contents.join("Info.plist");
    if std::fs::read(&plist_path).ok().as_deref() != Some(plist.as_bytes()) {
        std::fs::write(&plist_path, plist.as_bytes()).ok()?;
    }
    Some(bundled_exe)
}

#[cfg(target_os = "macos")]
fn ensure_dev_bundle_icns(resources_dir: &Path) {
    let icns = resources_dir.join(MACOS_APP_ICON_FILENAME);
    let stamp = resources_dir.join(".icon.blake3");
    let hash = blake3::hash(DEV_APP_ICON_PNG).to_hex().to_string();
    if icns.is_file() && std::fs::read_to_string(&stamp).ok().as_deref() == Some(hash.as_str()) {
        return;
    }
    let staging = resources_dir.join("app.iconset");
    let _ = std::fs::remove_dir_all(&staging);
    if std::fs::create_dir_all(&staging).is_err() {
        return;
    }
    let source = staging.join("icon_512x512@2x.png");
    if std::fs::write(&source, DEV_APP_ICON_PNG).is_err() {
        let _ = std::fs::remove_dir_all(&staging);
        return;
    }
    for (name, px) in [
        ("icon_16x16.png", "16"),
        ("icon_16x16@2x.png", "32"),
        ("icon_32x32.png", "32"),
        ("icon_32x32@2x.png", "64"),
        ("icon_128x128.png", "128"),
        ("icon_128x128@2x.png", "256"),
        ("icon_256x256.png", "256"),
        ("icon_256x256@2x.png", "512"),
        ("icon_512x512.png", "512"),
    ] {
        let out = staging.join(name);
        let _ = crate::platform::process::command("/usr/bin/sips")
            .args(["-z", px, px])
            .arg(&source)
            .arg("--out")
            .arg(&out)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let ok = crate::platform::process::command("/usr/bin/iconutil")
        .args(["-c", "icns"])
        .arg(&staging)
        .arg("-o")
        .arg(&icns)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    let _ = std::fs::remove_dir_all(&staging);
    if ok {
        let _ = std::fs::write(&stamp, hash.as_bytes());
    }
}

#[cfg(target_os = "macos")]
fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/integration/po_platform/app_icon.rs"]
mod integration_tests;
