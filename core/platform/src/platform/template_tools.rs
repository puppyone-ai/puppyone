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

const RUST: &str = "1.97.1";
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
        .map(|_| ())
        .map_err(|err| err.chars().take(6000).collect())
    }
}

pub fn available(cache: &Path, cancel: &AtomicBool) -> bool {
    let Some(tools) = Tools::discover(cache) else {
        return false;
    };
    // A rustup proxy alone is not a working toolchain.
    tools
        .run(&tools.cargo, &["--version"], cache, &[], 15, cancel)
        .is_ok()
        && tools
            .run(
                Path::new(&binary("rustc")),
                &["--version"],
                cache,
                &[],
                15,
                cancel,
            )
            .is_ok()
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

/// Called only by the distinct Install Rust action, never by the watcher.
pub fn install(cache: &Path, cancel: &AtomicBool) -> Result<(), String> {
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
            RUST,
            "--target",
            "wasm32-unknown-unknown",
        ],
        root,
        &[("RUSTUP_INIT_SKIP_PATH_CHECK", "yes")],
        1800,
        cancel,
    )?;
    tools.run(&tools.cargo, &["--version"], root, &[], 30, cancel)?;
    fs::write(root.join("ready"), RUST).map_err(|e| e.to_string())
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
mod integration_tests {
    use super::*;

    #[test]
    fn template_tools_verify_the_pinned_installer_before_launch() {
        let data = b"test";
        let sum = format!("{:x}", Sha256::digest(data));
        assert!(verify(data, &sum).is_ok());
        assert!(verify(b"changed", &sum).is_err());
        if let Some((_, sum)) = installer() {
            assert_eq!(sum.len(), 64);
            assert!(sum.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(verify(data, sum).is_err());
        }
    }
    #[test]
    fn template_tools_cancel_before_launch_and_ignore_partial_installs() {
        let cache = tempfile::tempdir().unwrap();
        let tools = Tools::local(cache.path());
        fs::create_dir_all(tools.cargo.parent().unwrap()).unwrap();
        fs::write(&tools.cargo, b"").unwrap();
        assert!(Tools::discover(cache.path()).is_none_or(|t| t.private.is_none()));
        let cancelled = AtomicBool::new(true);
        let result = tools.run(
            &tools.cargo,
            &["--version"],
            cache.path(),
            &[],
            1,
            &cancelled,
        );
        assert!(result.unwrap_err().contains("cancelled"));
    }
}
