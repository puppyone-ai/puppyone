//! A generation owns its executable and window. Only switch after a first
//! frame. The signed app never dlopens this code, even on a second launch.
use super::workspace::{MAX_SOURCE, Workspace, bounded_read, inputs};
use crate::platform::template_tools;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
#[path = "../../../../build/style_source.rs"]
mod style_source;

pub(super) fn compiler() -> Result<String, String> {
    fs::read_to_string(template_tools::native_resources()?.join("native-ui-rustc.txt"))
        .map_err(|_| "This app build does not include the native UI SDK".into())
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(super) fn unpack(resources: &Path, cache: &Path) -> Result<PathBuf, String> {
    let hash = fs::read_to_string(resources.join("native-ui-sdk.sha256"))
        .map_err(|_| "Native UI SDK missing from this build".to_string())?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid native UI SDK version".into());
    }
    let dir = cache.join(format!("native-{hash}"));
    if dir.join("externs.txt").is_file() {
        return Ok(dir);
    }
    let temp = tempfile::tempdir_in(cache).map_err(err)?;
    let mut input = fs::File::open(resources.join("native-ui-sdk.tar.gz")).map_err(err)?;
    let mut hasher = Sha256::new();
    io::copy(&mut input, &mut hasher).map_err(err)?;
    if format!("{:x}", hasher.finalize()) != hash {
        return Err("Incomplete native UI SDK".into());
    }
    io::Seek::rewind(&mut input).map_err(err)?;
    tar::Archive::new(flate2::read::GzDecoder::new(input))
        .unpack(temp.path())
        .map_err(err)?;
    if let Err(e) = fs::rename(temp.path(), &dir)
        && !dir.join("externs.txt").is_file()
    {
        return Err(err(e));
    }
    Ok(dir)
}

pub(super) struct Window {
    process: Option<(Child, tempfile::TempDir)>,
    ready: bool,
    pub sample: Option<super::super::creative::Sample>,
}

impl Drop for Window {
    fn drop(&mut self) {
        let Some((mut child, stage)) = self.process.take() else {
            return;
        };
        let ready = self.ready;
        // EOF asks the desktop to use its ordinary save/close workflow.
        // Only a process that never presented a frame is forcibly stopped.
        drop(child.stdin.take());
        std::thread::spawn(move || {
            if !ready {
                let _ = child.kill();
            }
            let _ = child.wait();
            drop(stage);
        });
    }
}

impl Window {
    pub fn exited(&mut self) -> Option<Result<(), String>> {
        let (child, stage) = self.process.as_mut()?;
        match child.try_wait() {
            Ok(None) => None,
            Ok(Some(s)) if s.success() => Some(Ok(())),
            Ok(Some(s)) => Some(Err(bounded_read(&stage.path().join("ready.error"), 8192)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .unwrap_or_else(|| format!("Developer window exited ({s})")))),
            Err(e) => Some(Err(err(e))),
        }
    }
}

/// Internal, read-only command. It only prints Rust module declarations.
pub(crate) fn inspect_native(id: &str) -> Result<String, String> {
    if !super::distribution::valid(id) {
        return Err("Invalid local style name".into());
    }
    style_source::generate(Path::new("style"), id)
}

fn snapshot(
    folder: &Workspace,
    stage: &Path,
    before: blake3::Hash,
    cancel: &AtomicBool,
) -> Result<bool, String> {
    let source = folder.source();
    let destination = stage.join("style");
    fs::create_dir(&destination).map_err(err)?;
    let mut hash = blake3::Hasher::new();
    for path in inputs(&source)? {
        let bytes = bounded_read(&path, MAX_SOURCE)?;
        hash.update(path.as_os_str().as_encoded_bytes())
            .update(&[0])
            .update(blake3::hash(&bytes).as_bytes());
        let dest = destination.join(path.strip_prefix(&source).map_err(err)?);
        fs::create_dir_all(dest.parent().unwrap()).map_err(err)?;
        fs::write(dest, bytes).map_err(err)?;
    }
    if hash.finalize() != before {
        return Ok(false);
    }
    // Parsing is fallible, including stack exhaustion in a deeply nested
    // Rust file. Let a short-lived process read just the captured inputs.
    let code = template_tools::native_registration(stage, &folder.id, cancel)?;
    fs::write(
        stage.join("entry.rs"),
        format!("{code}\nfn main(){{puppyone_desktop::launch_with_regions(style(), regions)}}\n"),
    )
    .map_err(err)?;
    Ok(true)
}

pub(super) fn build(
    folder: &Workspace,
    before: blake3::Hash,
    cancel: &AtomicBool,
) -> Result<Option<Window>, String> {
    let kit = unpack(&template_tools::native_resources()?, &folder.cache)?;
    start(folder, before, cancel, &kit)
}

pub(super) fn start(
    folder: &Workspace,
    before: blake3::Hash,
    cancel: &AtomicBool,
    kit: &Path,
) -> Result<Option<Window>, String> {
    let temp = tempfile::tempdir_in(&folder.cache).map_err(err)?;
    let stage = temp.path();
    if !snapshot(folder, stage, before, cancel)? {
        return Ok(None);
    }
    let exe = template_tools::native_window(&folder.cache, kit, stage, cancel)?;
    if cancel.load(Ordering::Acquire) || folder.signature()? != before {
        return Ok(None);
    }
    let ready = stage.join("ready");
    let mut cmd = template_tools::developer_command(exe, stage, kit)?;
    let child = cmd
        .current_dir(stage)
        .env("PUPPYONE_NATIVE_READY", &ready)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(err)?;
    let mut running = Window {
        process: Some((child, temp)),
        ready: false,
        sample: None,
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        if let Some(result) = running.exited() {
            result?;
            return Err("Developer window closed before its first frame".into());
        }
        if ready.exists() {
            break;
        }
        if Instant::now() > deadline {
            return Err("Developer window timed out before its first frame".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    if folder.signature()? != before {
        return Ok(None);
    }
    running.sample = bounded_read(&ready, 640)
        .ok()
        .and_then(|bytes| super::super::creative::Sample::decode(&bytes));
    running.ready = true;
    Ok(Some(running))
}

/// Explicit local smoke test for packaged dev-capture builds. The release
/// binary has no command-line switch for running a user's source directory.
#[cfg(feature = "dev-capture")]
pub(crate) fn capture(id: &str) -> Result<(), String> {
    if !super::distribution::valid(id)
        || [
            "PUPPYONE_SCREENSHOT",
            "PUPPYONE_RUST_DATA_DIR",
            "PUPPYONE_APPEARANCE_DIR",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_none())
    {
        return Err("An isolated capture profile is required".into());
    }
    let folder = Workspace::current(id);
    folder.prepare()?;
    let mut active =
        build(&folder, folder.signature()?, &AtomicBool::new(false))?.ok_or("inputs changed")?;
    let deadline = Instant::now() + Duration::from_secs(35);
    loop {
        if let Some(done) = active.exited() {
            return done;
        }
        if Instant::now() > deadline {
            return Err("capture timed out".into());
        }
        std::thread::sleep(Duration::from_millis(80));
    }
}
