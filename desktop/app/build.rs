#[path = "build/template_kit.rs"]
mod template_kit;

#[path = "build/style_source.rs"]
mod style_source;
fn main() {
    println!("cargo:rerun-if-changed=build/style_source.rs");
    println!("cargo:rerun-if-changed=../ui-templates/src/signature.rs");
    println!("cargo:rerun-if-changed=../ui-templates/src/areas.rs");
    template_kit::pack().expect("package template author SDK");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PUPPYONE_RELEASE_CHANNEL");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        // The release target predates ScreenCaptureKit. Loading the desktop
        // must not require it on machines without iPhone Mirroring.
        println!("cargo:rustc-link-arg=-Wl,-weak_framework,ScreenCaptureKit");
    }
    if target_os != "windows" {
        return;
    }

    // Match macOS/Linux's 8 MiB main-thread stack on Windows (MSVC defaults to
    // 1 MiB, which overflows `__chkstk` in deep GPUI view trees inside Win32
    // `WndProc` paint callbacks).
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_env == "msvc" {
        println!("cargo:rustc-link-arg-bin=puppy-one-rust=/STACK:8388608");
    } else if target_env == "gnu" {
        println!("cargo:rustc-link-arg-bin=puppy-one-rust=-Wl,--stack,8388608");
    }

    embed_windows_icon();
}

#[cfg(windows)]
fn embed_windows_icon() {
    use std::path::PathBuf;

    let channel = std::env::var("PUPPYONE_RELEASE_CHANNEL")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let icon_name = match channel.as_str() {
        "internal" | "stable" => "puppy-app-image.ico",
        _ => "puppy-app-image-gpui-dev.ico",
    };
    let manifest_dir = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by Cargo"),
    );
    let icon_path = manifest_dir
        .join("../../assets")
        .join("release")
        .join(icon_name);
    println!("cargo:rerun-if-changed={}", icon_path.display());
    if !icon_path.is_file() {
        println!(
            "cargo:warning=Skipping Windows icon embedding; missing {}",
            icon_path.display()
        );
        return;
    }
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let rc_path = out_dir.join("puppyone-app-icon.rc");
    // RC files treat `\\` as escaped backslashes; forward slashes work cleanly in both rc.exe and llvm-rc.
    let rc_icon = icon_path.to_string_lossy().replace('\\', "/");
    let rc_contents = format!("1 ICON \"{rc_icon}\"\n");
    std::fs::write(&rc_path, rc_contents).expect("write Windows icon .rc file");
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .expect("compile Windows icon resource");
}

#[cfg(not(windows))]
fn embed_windows_icon() {}
