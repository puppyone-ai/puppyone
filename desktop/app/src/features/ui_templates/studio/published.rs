//! A saved native appearance is an immutable source generation plus an
//! application-local approval for one specific build. A copied style directory
//! or an edited session record cannot grant execution. Never run from the cache.
use super::{Workspace, developer, distribution, workspace};
use crate::platform::paths;
use crate::platform::template_tools;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn executable(dir: &Path) -> PathBuf {
    dir.join(format!(
        "puppyone-developer{}",
        std::env::consts::EXE_SUFFIX
    ))
}

/// Digest the executable before the preview starts, not after the user clicks Save.
pub(super) struct Program {
    pub exe: PathBuf,
    pub kit: PathBuf,
    pub inputs: blake3::Hash,
    digest: blake3::Hash,
    runtime: blake3::Hash,
}
impl Program {
    pub(super) fn read(exe: &Path, kit: &Path, inputs: blake3::Hash) -> Result<Self> {
        // The SDK directory name identifies the packaged archive. Also bind
        // the actual dynamic runtime, since its extracted copy is writable.
        let manifest = workspace::bounded_read(&kit.join("externs.txt"), 4096)?;
        let name = std::str::from_utf8(&manifest)
            .map_err(err)?
            .lines()
            .find_map(|line| line.strip_prefix("puppyone_desktop="))
            .filter(|name| Path::new(name).file_name() == Some((*name).as_ref()))
            .ok_or("Missing native appearance runtime")?;
        let library = kit.join(name);
        if !library.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err("Invalid native appearance runtime".into());
        }
        let mut runtime = blake3::Hasher::new();
        runtime.update(&manifest);
        runtime
            .update_reader(fs::File::open(library).map_err(err)?)
            .map_err(err)?;
        Self::with_runtime(exe, kit, inputs, runtime.finalize())
    }

    // The runtime was checked on the build worker. Copying an approved
    // preview on Save only needs to verify the small style program again.
    fn with_runtime(
        exe: &Path,
        kit: &Path,
        inputs: blake3::Hash,
        runtime: blake3::Hash,
    ) -> Result<Self> {
        let mut hash = blake3::Hasher::new();
        hash.update(runtime.as_bytes()).update(inputs.as_bytes());
        // The linked kit and stdlib paths are part of the executable's ABI.
        hash.update(kit.as_os_str().as_encoded_bytes()).update(&[0]);
        if !exe
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 128 * 1024 * 1024)
        {
            return Err("Invalid appearance executable".into());
        }
        let sidecar = exe.with_file_name("stdlib.path");
        if sidecar.exists() {
            hash.update(blake3::hash(&workspace::bounded_read(&sidecar, 4096)?).as_bytes());
        }
        io::copy(&mut fs::File::open(exe).map_err(err)?, &mut hash).map_err(err)?;
        Ok(Self {
            exe: exe.into(),
            kit: kit.into(),
            inputs,
            runtime,
            digest: hash.finalize(),
        })
    }

    fn copy(from: &Path, dir: &Path) -> Result<PathBuf> {
        if !from
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 128 * 1024 * 1024)
        {
            return Err("Missing appearance executable".into());
        }
        let sidecar = from.with_file_name("stdlib.path");
        if sidecar.exists() {
            fs::write(
                dir.join("stdlib.path"),
                workspace::bounded_read(&sidecar, 4096)?,
            )
            .map_err(err)?;
        }
        let dest = executable(dir);
        fs::copy(from, &dest).map_err(err)?;
        Ok(dest)
    }
}

#[derive(Clone)]
pub(in crate::features::ui_templates) struct Release {
    folder: Workspace,
    approvals: PathBuf,
    generation: String,
}
pub(in crate::features::ui_templates) enum Launch {
    Confirm(blake3::Hash, Option<template_tools::sdk::Needs>),
    Ready(Box<developer::Window>),
}
impl Release {
    pub fn new(id: &str, generation: &str) -> Result<Self> {
        if !id.starts_with("creative-")
            || !distribution::valid(id)
            || !generation.starts_with("save-")
            || !distribution::valid(generation)
        {
            return Err("Invalid saved appearance".into());
        }
        Ok(Self {
            folder: Workspace::current(id),
            approvals: paths::data_dir().join("appearance-approvals"),
            generation: generation.to_owned(),
        })
    }
    pub fn source(&self) -> PathBuf {
        self.folder
            .config
            .join("creative")
            .join(&self.folder.id)
            .join(&self.generation)
    }
    fn key(&self) -> String {
        blake3::hash(self.source().as_os_str().as_encoded_bytes())
            .to_hex()
            .to_string()
    }
    fn cached(&self, digest: &blake3::Hash) -> PathBuf {
        self.folder.cache.join(format!("look-{}", digest.to_hex()))
    }

    // Cache bytes first. The small profile receipt is the last atomic write.
    pub fn approve(&self, window: &developer::Window, signature: blake3::Hash) -> Result<()> {
        self.store(&window.program, signature)
    }
    fn store(&self, program: &Program, signature: blake3::Hash) -> Result<()> {
        if signature != program.inputs {
            return Err("The appearance changed after preview".into());
        }
        let stage = tempfile::tempdir_in(&self.folder.cache).map_err(err)?;
        let copy = Program::copy(&program.exe, stage.path())?;
        if Program::with_runtime(&copy, &program.kit, signature, program.runtime)?.digest
            != program.digest
        {
            return Err("The preview executable changed".into());
        }
        let dest = self.cached(&program.digest);
        if !dest.exists() {
            fs::rename(stage.path(), &dest).map_err(err)?;
        } else if !dest.symlink_metadata().is_ok_and(|m| m.is_dir())
            || !Program::with_runtime(&executable(&dest), &program.kit, signature, program.runtime)
                .is_ok_and(|p| p.digest == program.digest)
        {
            // Replace just this cache entry. Never follow, overwrite or execute a bad link.
            let old = tempfile::tempdir_in(&self.folder.cache).map_err(err)?;
            fs::rename(&dest, old.path().join("old")).map_err(err)?;
            fs::rename(stage.path(), &dest).map_err(err)?;
        }
        workspace::regular_dir(&self.approvals)?;
        workspace::atomic_write(&self.approvals, &self.key(), program.digest.as_bytes())
    }

    fn cached_program(&self, stage: &Path, kit: &Path, inputs: blake3::Hash) -> Option<Program> {
        let raw = workspace::bounded_read(&self.approvals.join(self.key()), 32).ok()?;
        let digest = blake3::Hash::from_bytes(raw.try_into().ok()?);
        let dest = self.cached(&digest);
        if !dest.symlink_metadata().ok()?.is_dir() {
            return None;
        }
        let path = Program::copy(&executable(&dest), stage).ok()?;
        let program = Program::read(&path, kit, inputs).ok()?;
        (program.digest == digest).then_some(program)
    }

    /// A cache miss never authorizes a build. The prompt is bound to the
    /// content of this saved generation, never the live editing directory.
    pub fn launch(&self, approval: Option<blake3::Hash>, cancel: &AtomicBool) -> Result<Launch> {
        let source = self.source();
        workspace::regular_dir(&self.folder.cache)?;
        let temp = tempfile::tempdir_in(&self.folder.cache).map_err(err)?;
        let stage = temp.path();
        let inputs = workspace::fingerprint(&source, Some(&stage.join("style")))?;
        if cancel.load(Ordering::Acquire) || approval.is_some_and(|a| a != inputs) {
            return Err("The saved appearance changed".into());
        }
        let sdk = template_tools::sdk::Sdk::current()?;
        let needs = sdk.needs(&self.folder.cache, cancel)?;
        let kit = if needs.missing() {
            if approval.is_none() {
                return Ok(Launch::Confirm(inputs, Some(needs)));
            }
            sdk.prepare(&self.folder.cache, cancel, |_| {})?
        } else {
            sdk.local(&self.folder.cache, cancel)?
        };
        let program = if approval.is_some() {
            let exe = developer::compile(&self.folder, &kit, stage, cancel)?;
            Program::read(&exe, &kit, inputs)?
        } else if let Some(program) = self.cached_program(stage, &kit, inputs) {
            program
        } else {
            return Ok(Launch::Confirm(inputs, None));
        };
        let window = developer::run(temp, &source, program, cancel, true)?
            .ok_or("Appearance launch cancelled or source changed")?;
        if approval.is_some() && !cancel.load(Ordering::Acquire) {
            self.approve(&window, inputs)?;
        }
        Ok(Launch::Ready(Box::new(window)))
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/ui/integration/po_app/ui_templates/studio/published.rs"]
mod integration_tests;
