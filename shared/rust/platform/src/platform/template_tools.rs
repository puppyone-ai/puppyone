//! Tooling for explicit, session-only local template authoring. Installed
//! community data never invokes these functions. A child is not a sandbox.
use super::{environment, process};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub mod sdk;

const MAX_DOWNLOAD: usize = 32 * 1024 * 1024;
fn binary(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

struct Tools {
    cargo: PathBuf,
    private: Option<PathBuf>,
}
impl Tools {
    fn local(cache: &Path) -> Self {
        let home = cache.join("rust");
        Self {
            cargo: home.join("cargo/bin").join(binary("cargo")),
            private: Some(home),
        }
    }
    fn discover(cache: &Path) -> Option<Self> {
        let local = Self::local(cache);
        if local.cargo.is_file() && local.private.as_ref()?.join("ready").is_file() {
            return Some(local);
        }
        environment::search_dirs()
            .into_iter()
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(binary("cargo")))
            .find(|p| p.is_file())
            .map(|cargo| Self {
                cargo,
                private: None,
            })
    }
    fn run(
        &self,
        executable: &Path,
        args: &[&str],
        cwd: &Path,
        extra: &[(&str, &str)],
        seconds: u64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.output(executable, args, cwd, extra, seconds, cancel)
            .map(|_| ())
    }
    fn output(
        &self,
        executable: &Path,
        args: &[&str],
        cwd: &Path,
        extra: &[(&str, &str)],
        seconds: u64,
        cancel: &AtomicBool,
    ) -> Result<process::Output, String> {
        let mut vars = vec![];
        for key in [
            "HOME",
            "USER",
            "USERPROFILE",
            "HOMEDRIVE",
            "HOMEPATH",
            "TMPDIR",
            "TEMP",
            "TMP",
            "SYSTEMROOT",
            "WINDIR",
            "COMSPEC",
            "PATHEXT",
            "LOCALAPPDATA",
            "APPDATA",
            "DEVELOPER_DIR",
            "SDKROOT",
            "LANG",
            "CARGO_NET_OFFLINE",
        ] {
            if let Ok(value) = env::var(key) {
                vars.push((key, value));
            }
        }
        let mut dirs = environment::search_dirs();
        dirs.retain(|p| p.is_absolute());
        if let Some(parent) = self.cargo.parent() {
            dirs.insert(0, parent.to_owned());
        }
        vars.push((
            "PATH",
            env::join_paths(dirs)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .into_owned(),
        ));
        if let Some(root) = &self.private {
            vars.push((
                "CARGO_HOME",
                root.join("cargo").to_string_lossy().into_owned(),
            ));
            vars.push((
                "RUSTUP_HOME",
                root.join("rustup").to_string_lossy().into_owned(),
            ));
        } else {
            for key in ["RUSTUP_HOME", "CARGO_HOME"] {
                if let Ok(value) = env::var(key) {
                    vars.push((key, value));
                }
            }
        }
        let mut fields: Vec<_> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
        fields.extend_from_slice(extra);
        process::run_clean(
            executable,
            args,
            cwd,
            Duration::from_secs(seconds),
            cancel,
            &fields,
        )
        .map_err(|err| err.chars().take(6000).collect())
    }
}

pub fn available(cache: &Path, expected: &[u8], cancel: &AtomicBool) -> bool {
    let Some(tools) = Tools::discover(cache) else {
        return false;
    };
    let compiler = tools.cargo.with_file_name(binary("rustc"));
    tools
        .output(&compiler, &["-vV"], cache, &[], 15, cancel)
        .is_ok_and(|out| out.stdout == expected)
}

#[cfg(target_os = "macos")]
mod sandbox;

/// Run the embedded workspace from a private cache. No executable, command
/// arguments, Cargo files or working directory are taken from installed packs.
pub fn build(
    cache: &Path,
    sdk: &Path,
    source: &Path,
    output: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let tools = Tools::discover(cache).ok_or("Cargo unavailable")?;
    let target = cache.join("build");
    #[cfg(target_os = "macos")]
    {
        sandbox::export(&tools, sdk, source, output, &target, cancel)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let src = source.to_str().ok_or("invalid template path")?;
        let out = output.to_str().ok_or("invalid output path")?;
        let env = [
            (
                "CARGO_TARGET_DIR",
                target.to_str().ok_or("invalid cache path")?,
            ),
            ("PUPPYONE_TEMPLATE_SOURCE", src),
            ("CARGO_TERM_COLOR", "never"),
        ];
        tools.run(
            &tools.cargo,
            &[
                "build",
                "--quiet",
                "--jobs",
                "6",
                "--bin",
                "puppyone-template",
            ],
            sdk,
            &env,
            1800,
            cancel,
        )?;
        tools.run(
            &target.join("debug").join(binary("puppyone-template")),
            &[out, "--adaptive"],
            sdk,
            &[],
            20,
            cancel,
        )
    }
}

// SHA-256 from the versioned rustup 1.29.0 archive, not a moving release URL.
// https://rust-lang.github.io/rustup/installation/other.html
fn installer() -> Option<(&'static str, &'static str)> {
    Some(match (env::consts::ARCH, env::consts::OS) {
        ("aarch64", "macos") => (
            "aarch64-apple-darwin",
            "aeb4105778ca1bd3c6b0e75768f581c656633cd51368fa61289b6a71696ac7e1",
        ),
        ("aarch64", "windows") => (
            "aarch64-pc-windows-msvc",
            "3af309e6c3062aa11df0e932954f69d13b734d8a431e593812f3ecd9ff9e6ef6",
        ),
        ("aarch64", "linux") => (
            "aarch64-unknown-linux-gnu",
            "9732d6c5e2a098d3521fca8145d826ae0aaa067ef2385ead08e6feac88fa5792",
        ),
        ("x86_64", "macos") => (
            "x86_64-apple-darwin",
            "33cf85df9142bc6d29cbc62fa5ca1d4c29622cddb55213a4c1a43c457fb9b2d7",
        ),
        ("x86_64", "windows") => (
            "x86_64-pc-windows-msvc",
            "86478e53f769379d7f0ebfa7c9aa97cb76ca92233f79aa2cc0dbee2efaac73c7",
        ),
        ("x86_64", "linux") => (
            "x86_64-unknown-linux-gnu",
            "4acc9acc76d5079515b46346a485974457b5a79893cfb01112423c89aeb5aa10",
        ),
        _ => return None,
    })
}

fn verify(bytes: &[u8], expected: &str) -> Result<(), String> {
    if bytes.len() > MAX_DOWNLOAD || format!("{:x}", Sha256::digest(bytes)) != expected {
        return Err("Rust installer checksum mismatch".into());
    }
    Ok(())
}

/// Only after explicit tool installation consent. The watcher never installs Rust.
pub fn install(cache: &Path, compiler: &str, cancel: &AtomicBool) -> Result<(), String> {
    let version = compiler
        .lines()
        .find_map(|v| v.strip_prefix("release: "))
        .ok_or("Missing SDK compiler version")?;
    if version.split('.').count() != 3 || !version.split('.').all(|n| n.parse::<u32>().is_ok()) {
        return Err("Install the SDK's exact compiler manually".into());
    }
    use futures_util::StreamExt;
    let (host, checksum) = installer().ok_or("Install Rust for this platform")?;
    let name = binary("rustup-init");
    let url = format!("https://static.rust-lang.org/rustup/archive/1.29.0/{host}/{name}");
    let tools = Tools::local(cache);
    let root = tools.private.as_ref().unwrap();
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let bytes = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(async {
            let client = super::proxy::system(reqwest::Client::builder())
                .redirect_policy(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(120))
                .build()
                .map_err(|e| e.to_string())?;
            let response = client
                .get(url)
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?;
            let mut stream = response.bytes_stream();
            let mut bytes = Vec::new();
            while let Some(part) = stream.next().await {
                let part = part.map_err(|e| e.to_string())?;
                if cancel.load(Ordering::Acquire) || bytes.len() + part.len() > MAX_DOWNLOAD {
                    return Err("Rust download cancelled or oversized".to_owned());
                }
                bytes.extend_from_slice(&part);
            }
            Ok(bytes)
        })?;
    verify(&bytes, checksum)?;
    let stage = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
    let exe = stage.path().join(name);
    fs::write(&exe, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    tools.run(
        &exe,
        &[
            "-y",
            "--no-modify-path",
            "--profile",
            "minimal",
            "--default-toolchain",
            version,
        ],
        root,
        &[("RUSTUP_INIT_SKIP_PATH_CHECK", "yes")],
        1800,
        cancel,
    )?;
    tools.run(&tools.cargo, &["--version"], root, &[], 30, cancel)?;
    fs::write(root.join("ready"), version).map_err(|e| e.to_string())
}

/// Build the portable library from the shipped workspace only. The user's
/// directory is never a Cargo workspace, and cannot supply flags or build hooks.
pub fn build_view(
    cache: &Path,
    sdk: &Path,
    stage: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let tools = Tools::discover(cache).ok_or("Rust toolchain unavailable")?;
    let target = cache.join("portable");
    let path = |p: &Path| {
        p.to_str()
            .map(str::to_owned)
            .ok_or("invalid build directory")
    };
    let env = [
        ("CARGO_TARGET_DIR", path(&target)?),
        ("CARGO_TERM_COLOR", "never".into()),
    ];
    let fields = env.each_ref().map(|(k, v)| (*k, v.as_str()));
    let triple = "wasm32-unknown-unknown";
    tools.run(&tools.cargo,&["build","--quiet","--release","-p","puppyone-ui","--target",triple],sdk,&fields,900,cancel)
        .map_err(|e|if e.contains("target may not be installed")||e.contains("can't find crate for"){format!("Install the Rust wasm32-unknown-unknown target with rustup target add wasm32-unknown-unknown. {e}")}else{e})?;
    let dir = target.join(triple).join("release");
    let library = format!("puppyone_ui={}", path(&dir.join("libpuppyone_ui.rlib"))?);
    let deps = format!("dependency={}", path(&dir.join("deps"))?);
    let host_deps = format!("dependency={}", path(&target.join("release/deps"))?);
    let args = [
        "--edition=2024",
        "--target",
        triple,
        "--crate-type=cdylib",
        "--crate-name",
        "agent_view",
        "--extern",
        &library,
        "-L",
        &deps,
        "-L",
        &host_deps,
        "-Copt-level=s",
        "-Cpanic=abort",
        "-Cstrip=symbols",
        "guest.rs",
        "-o",
        "view.wasm",
    ];
    let rustc = tools.cargo.with_file_name(binary("rustc"));
    #[cfg(target_os = "macos")]
    {
        // Compilation is separate from execution. Constrain rustc and its linker
        // as well, including include_bytes! and diagnostic expansion.
        let stage = stage.canonicalize().map_err(|e| e.to_string())?;
        let rustup = tools
            .private
            .as_ref()
            .map(|r| r.join("rustup"))
            .or_else(|| env::var_os("RUSTUP_HOME").map(PathBuf::from))
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".rustup")))
            .ok_or("missing rustup directory")?;
        let policy = r#"(version 1)
(allow default)
(deny network*)
(deny file-write*)
(allow file-write* (subpath (param "STAGE")) (literal "/dev/null"))
(deny file-read-data (subpath (param "HOME_DIR")) (subpath "/Users") (subpath "/private/tmp") (subpath "/private/var/folders"))
(allow file-read-data (subpath (param "RUSTUP")) (subpath (param "TOOLS")) (subpath (param "LIB")) (subpath (param "STAGE")))
(allow file-write* (subpath (string-append (param "RUSTUP") "/tmp")))"#;
        let mut params = Vec::new();
        for (key, p) in [
            (
                "HOME_DIR",
                PathBuf::from(env::var_os("HOME").ok_or("missing home")?),
            ),
            ("TOOLS", rustc.parent().unwrap().to_path_buf()),
            ("RUSTUP", rustup),
            ("LIB", target),
            ("STAGE", stage.clone()),
        ] {
            params.push(format!("{key}={}", path(&p.canonicalize().unwrap_or(p))?));
        }
        let mut sandbox = Vec::new();
        for param in &params {
            sandbox.extend(["-D", param.as_str()]);
        }
        sandbox.extend(["-p", policy, rustc.to_str().ok_or("invalid Rust path")?]);
        sandbox.extend(args);
        tools.run(
            Path::new("/usr/bin/sandbox-exec"),
            &sandbox,
            &stage,
            &[("TMPDIR", stage.to_str().unwrap())],
            90,
            cancel,
        )
    }
    #[cfg(not(target_os = "macos"))]
    tools.run(&rustc, &args, stage, &[], 90, cancel)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/platform/integration/po_platform/template_tools.rs"]
mod integration_tests;

/// Compile an application-owned entry point against a matching Rust runtime.
/// No dependency resolution or Cargo hooks run in the user's style directory.
pub fn native_window(
    cache: &Path,
    kit: &Path,
    stage: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let tools = Tools::discover(cache).ok_or("Rust is missing")?;
    let compiler = tools.cargo.with_file_name(binary("rustc"));
    let query = |args: &[&str]| {
        tools
            .output(&compiler, args, stage, &[], 15, cancel)
            .map(|o| o.stdout)
    };
    let expected = fs::read(kit.join("rustc.txt")).map_err(|e| e.to_string())?;
    if query(&["-vV"])? != expected {
        return Err(format!(
            "The UI SDK needs {}. Install its matching Rust toolchain.",
            String::from_utf8_lossy(&expected)
                .lines()
                .next()
                .unwrap_or("the packaged compiler")
        ));
    }
    let std =
        String::from_utf8(query(&["--print", "target-libdir"])?).map_err(|e| e.to_string())?;
    let std = std.trim();
    let target = stage.join(binary("puppyone-developer"));
    let mut fields = vec![
        "--edition=2024".to_string(),
        "-Cprefer-dynamic".into(),
        "-Cdebuginfo=0".into(),
        format!("-Ldependency={}", kit.display()),
    ];
    for entry in fs::read_to_string(kit.join("externs.txt"))
        .map_err(|e| e.to_string())?
        .lines()
    {
        let (name, file) = entry.split_once('=').ok_or("Missing SDK dependency")?;
        if !matches!(
            name,
            "puppyone_ui" | "gpui_kit" | "po_ui_templates" | "puppyone_desktop"
        ) || Path::new(file).file_name() != Some(file.as_ref())
        {
            return Err("Invalid SDK entry".into());
        }
        fields.extend([
            "--extern".into(),
            format!("{name}={}", kit.join(file).display()),
        ]);
    }
    #[cfg(unix)]
    for path in [kit, Path::new(std)] {
        fields.push("-Clink-arg=-Wl,-rpath".into());
        fields.push(format!("-Clink-arg={}", path.display()));
    }
    #[cfg(windows)]
    fs::write(stage.join("stdlib.path"), std).map_err(|e| e.to_string())?;
    fields.extend(["entry.rs".into(), "-o".into(), target.display().to_string()]);
    tools.run(
        &compiler,
        &fields.iter().map(String::as_str).collect::<Vec<_>>(),
        stage,
        &[],
        180,
        cancel,
    )?;
    Ok(target)
}

pub fn native_resources() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("Missing app resources")?;
    #[cfg(target_os = "macos")]
    if dir.ends_with("MacOS") {
        return Ok(dir.parent().unwrap().join("Resources"));
    }
    Ok(dir.to_owned())
}

pub fn developer_command(
    exe: PathBuf,
    stage: &Path,
    kit: &Path,
) -> Result<std::process::Command, String> {
    #[cfg(not(windows))]
    let _ = (stage, kit);
    #[cfg(windows)]
    let mut cmd = process::command(exe);
    #[cfg(windows)]
    {
        let std = fs::read_to_string(stage.join("stdlib.path")).map_err(|e| e.to_string())?;
        let path = std::env::var_os("PATH").unwrap_or_default();
        cmd.env(
            "PATH",
            std::env::join_paths(
                [kit.to_owned(), PathBuf::from(std)]
                    .into_iter()
                    .chain(std::env::split_paths(&path)),
            )
            .map_err(|e| e.to_string())?,
        );
    }
    #[cfg(not(windows))]
    let cmd = process::command(exe);
    Ok(cmd)
}

/// Parse only the staged source, with the same bounded child I/O as rustc.
/// This invocation cannot load a style or start a window.
pub fn native_registration(stage: &Path, id: &str, cancel: &AtomicBool) -> Result<String, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let output = process::run_clean(
        &exe,
        &["--inspect-native-ui", id],
        stage,
        Duration::from_secs(20),
        cancel,
        &[],
    )?;
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}
