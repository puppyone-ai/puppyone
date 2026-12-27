//! A generation owns its executable and window. Only switch after a first
//! frame. The signed app never dlopens this code, even on a second launch.
use super::workspace::{self, Workspace, bounded_read};
use crate::platform::template_tools;
use std::io::Write;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use template_tools::sdk::Sdk;
#[path = "../../../../build/style_source.rs"]
mod style_source;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(in crate::features::ui_templates) struct Window {
    pub(super) program: super::published::Program,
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
    pub fn promote(&mut self) -> Result<(), String> {
        self.process
            .as_mut()
            .and_then(|(child, _)| child.stdin.as_mut())
            .ok_or("The appearance window closed")?
            .write_all(b"+")
            .map_err(err)
    }
    pub fn request(&self) -> Option<String> {
        let (_, stage) = self.process.as_ref()?;
        let file = stage.path().join("select");
        if !file.exists() {
            return None;
        }
        let received = stage.path().join("reading");
        fs::rename(&file, &received).ok()?;
        let data = bounded_read(&received, 128);
        let _ = fs::remove_file(received);
        String::from_utf8(data.ok()?).ok()
    }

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

pub(super) fn compile(
    folder: &Workspace,
    kit: &Path,
    stage: &Path,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    // Parsing is fallible, including stack exhaustion in a deeply nested
    // Rust file. Let a short-lived process read just the captured inputs.
    let code = template_tools::native_registration(stage, &folder.id, cancel)?;
    fs::write(
        stage.join("entry.rs"),
        format!("{code}\nfn main(){{puppyone_desktop::launch_with_regions(style(), regions)}}\n"),
    )
    .map_err(err)?;
    template_tools::native_window(&folder.cache, kit, stage, cancel)
}

pub(super) fn build(
    folder: &Workspace,
    before: blake3::Hash,
    cancel: &AtomicBool,
) -> Result<Option<Window>, String> {
    let kit = Sdk::current()?.local(&folder.cache, cancel)?;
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
    let source = folder.source();
    if workspace::fingerprint(&source, Some(&stage.join("style")))? != before {
        return Ok(None);
    }
    let exe = compile(folder, kit, stage, cancel)?;
    let program = super::published::Program::read(&exe, kit, before)?;
    run(temp, &source, program, cancel, false)
}

pub(super) fn run(
    temp: tempfile::TempDir,
    source: &Path,
    program: super::published::Program,
    cancel: &AtomicBool,
    published: bool,
) -> Result<Option<Window>, String> {
    let stage = temp.path();
    let before = program.inputs;
    if cancel.load(Ordering::Acquire) || workspace::fingerprint(source, None)? != before {
        return Ok(None);
    }
    let ready = stage.join("ready");
    let mut cmd = template_tools::developer_command(program.exe.clone(), stage, &program.kit)?;
    cmd.env_remove("PUPPYONE_SAVED_APPEARANCE");
    if published {
        cmd.env("PUPPYONE_SAVED_APPEARANCE", "1");
    }
    let child = cmd
        .current_dir(stage)
        .env("PUPPYONE_NATIVE_READY", &ready)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(err)?;
    let mut running = Window {
        process: Some((child, temp)),
        program,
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
    if workspace::fingerprint(source, None)? != before {
        return Ok(None);
    }
    running.sample = bounded_read(&ready, 640)
        .ok()
        .and_then(|bytes| super::super::creative::Sample::decode(&bytes));
    if published && running.sample.is_none() {
        return Err("The saved appearance did not return a valid first frame".into());
    }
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
    use super::super::creative;
    use super::{Launch, Release};
    let folder = Workspace::current(id);
    let flag = AtomicBool::new(false);
    let mut active = match std::env::var("PUPPYONE_CAPTURE_SAVED").as_deref() {
        Ok("open") => {
            let item = creative::read_saved(&folder.config)
                .into_iter()
                .find(|s| s.id == id && s.native)
                .ok_or("Missing saved style")?;
            match Release::new(id, &item.generation)?.launch(None, &flag)? {
                Launch::Ready(window) => *window,
                Launch::Confirm(..) => return Err("Saved build requires approval".into()),
            }
        }
        mode => {
            folder.prepare()?;
            let window = build(&folder, folder.signature()?, &flag)?.ok_or("inputs changed")?;
            if mode == Ok("save") {
                let mut draft = creative::CaptureDraft::open(&folder.config, id, false)?;
                if draft.id != id || window.sample.is_none() {
                    return Err("Missing native preview".into());
                }
                draft.sample = window.sample.clone();
                draft.publish("Native fixture", |item, sig| {
                    Release::new(id, &item.generation)?.approve(&window, sig)
                })?;
            }
            window
        }
    };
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
