//! The working directory stays at the same path for the lifetime of a chat.
//! A saved generation is immutable. Only the small session record points at it.
use super::super::{
    TemplateStore,
    distribution::{self, Files},
    studio::workspace,
};
use crate::features::{
    chat_session::AgentRouting,
    settings::{AgentRoutePatch, AgentRoutePreference, AgentRoutingPreferences},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    fs, io,
    path::{Path, PathBuf},
};

use super::Sample;
type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::features::ui_templates) struct Swatches(pub [po_ui_templates::theme::Swatches; 2]);
impl Swatches {
    pub fn over(mut self, sample: Option<&Sample>) -> Self {
        if let Some(sample) = sample {
            for (row, defaults) in self.0.iter_mut().zip(sample.colors.0) {
                for (value, fallback) in row.iter_mut().zip(defaults) {
                    *value = value.or(fallback);
                }
            }
        }
        self
    }
    pub fn source(&self) -> String {
        let line = |values: po_ui_templates::theme::Swatches| {
            values
                .into_iter()
                .map(|value| {
                    value.map_or_else(|| "None".to_owned(), |v| format!("Some(0x{v:08x})"))
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "// PuppyOne Creative Mode · managed colour picker overrides (RRGGBBAA).\n// Canvas, sidebar, text, accent, bubble, highlight. Edit theme.rs for custom Rust.\nuse po_ui_templates::theme::Swatches;\npub const LIGHT: Swatches = [{}];\npub const DARK: Swatches = [{}];\n",
            line(self.0[0]),
            line(self.0[1])
        )
    }
    /// Read only our own generated constants. No Rust parser or executable in
    /// the official process. Leave hand-edited Rust alone, including comments.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        const BAD: &str = "canvas.rs contains other edits. Keep those edits in theme.rs before using the colour picker.";
        if bytes.len() > 1024 {
            return Err(BAD.into());
        }
        let mut colors = Self::default();
        for (row, line) in colors
            .0
            .iter_mut()
            .zip(std::str::from_utf8(bytes).map_err(err)?.lines().skip(3))
        {
            let entries = line
                .split_once('[')
                .and_then(|(_, s)| s.strip_suffix("];"))
                .ok_or(BAD)?;
            for (slot, field) in row.iter_mut().zip(entries.split(", ")) {
                if field != "None" {
                    let hex = field
                        .strip_prefix("Some(0x")
                        .and_then(|s| s.strip_suffix(')'))
                        .ok_or(BAD)?;
                    *slot = Some(u32::from_str_radix(hex, 16).map_err(|_| BAD)?);
                }
            }
        }
        if colors.source().as_bytes() != bytes {
            return Err(BAD.into());
        }
        Ok(colors)
    }
    fn read(files: &Files) -> Result<Self> {
        files
            .get(Path::new("canvas.rs"))
            .map_or_else(|| Ok(Self::default()), |bytes| Self::parse(bytes))
    }
}

const MAX_RECORD_BYTES: usize = 8192;

#[derive(Default, Clone, Serialize, Deserialize)]
struct Record {
    base: String,
    name: String,
    generation: Option<String>,
    runtime: Option<String>,
    session: Option<String>,
    // `runtime` and `session` remain the active pair for existing drafts.
    #[serde(default)]
    other_sessions: BTreeMap<String, String>,
    #[serde(default)]
    routes: BTreeMap<String, AgentRoutePreference>,
    original: String,
    native: bool,
}
#[derive(Clone)]
pub(in crate::features::ui_templates) struct Saved {
    pub id: String,
    pub name: String,
    pub base: String,
    pub colors: Swatches,
    pub native: bool,
    pub generation: String,
}

fn read_record(root: &Path, id: &str) -> Option<Record> {
    if !id.starts_with("creative-") || !distribution::valid(id) {
        return None;
    }
    let path = root.join("creative").join(id);
    if !path.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let file = path.join("session.json");
    let stat = file.symlink_metadata().ok()?;
    if !stat.is_file() || stat.len() > MAX_RECORD_BYTES as u64 {
        return None;
    }
    let r: Record = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    if !TemplateStore::bundled_ids().any(|name| name == r.base)
        || r.generation
            .as_ref()
            .is_some_and(|s| !distribution::valid(s) || !s.starts_with("save-"))
        || r.name.chars().count() > 48
        || r.name.chars().any(char::is_control)
    {
        return None;
    }
    Some(r)
}

pub(super) fn saved(root: &Path) -> Vec<Saved> {
    let meta = root.join("creative");
    distribution::names(&meta)
        .into_iter()
        .filter_map(|id| {
            let r = read_record(root, &id)?;
            let copy = meta.join(&id).join(r.generation.as_ref()?);
            if !copy.symlink_metadata().ok()?.is_dir() || r.name.trim().is_empty() {
                return None;
            }
            let path = copy.join("canvas.rs");
            let colors = match path.symlink_metadata() {
                Ok(m) if m.is_file() && m.len() <= 1024 => {
                    Swatches::parse(&fs::read(path).ok()?).ok()?
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => Swatches::default(),
                _ => return None,
            };
            let cached = read_sample(&meta.join(&id), &r);
            Some(Saved {
                id,
                name: r.name,
                base: r.base,
                colors: colors.over(cached.as_ref()),
                native: r.native,
                generation: r.generation?,
            })
        })
        .collect()
}

fn read_sample(meta: &Path, r: &Record) -> Option<Sample> {
    let file = meta.join(r.generation.as_ref()?).with_extension("board");
    Sample::decode(&workspace::bounded_read(&file, 640).ok()?)
}
fn authored(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("rs" | "png" | "jpg")
    )
}
fn digest(files: &Files) -> String {
    let mut h = blake3::Hasher::new();
    for (path, bytes) in files {
        if path == Path::new("canvas.rs") || !authored(path) {
            continue;
        }
        h.update(path.as_os_str().as_encoded_bytes())
            .update(&[0])
            .update(blake3::hash(bytes).as_bytes());
    }
    h.finalize().to_hex().to_string()
}
fn read_source(path: &Path) -> Result<Files> {
    workspace::inputs(path)?;
    distribution::snapshot(path).map_err(err)
}

pub(in crate::features::ui_templates) struct Draft {
    root: PathBuf,
    pub id: String,
    pub base: String,
    pub name: String,
    pub runtime: Option<String>,
    pub session: Option<String>,
    record: Record,
    last: Files,
    native: bool,
    pub sample: Option<Sample>,
    pub verified: Option<blake3::Hash>,
    undo: VecDeque<Files>,
}
impl Draft {
    pub fn open(root: &Path, choice: &str, fresh: bool) -> Result<Self> {
        let styles = root.join("styles");
        let meta = root.join("creative");
        for dir in [root, styles.as_path(), meta.as_path()] {
            distribution::directory(dir).map_err(err)?;
        }
        let existing = read_record(root, choice);
        let base = existing
            .as_ref()
            .map_or(choice, |r| r.base.as_str())
            .to_string();
        if !TemplateStore::bundled_ids().any(|id| id == base) {
            return Err("Unknown starting style".into());
        }
        let active = if fresh {
            None
        } else if let Some(r) = existing.clone() {
            Some((choice.to_owned(), r))
        } else {
            distribution::names(&meta)
                .into_iter()
                .filter_map(|id| {
                    let r = read_record(root, &id)?;
                    if r.generation.is_some() || r.base != base {
                        return None;
                    }
                    Some((
                        meta.join(&id)
                            .join("session.json")
                            .metadata()
                            .ok()?
                            .modified()
                            .ok()?,
                        id,
                        r,
                    ))
                })
                .max_by_key(|entry| entry.0)
                .map(|(_, id, r)| (id, r))
        };
        let (id, record) = if let Some(active) = active {
            active
        } else {
            let id = format!("creative-{}", uuid::Uuid::new_v4().simple());
            let original = distribution::original(&styles, &base).map_err(err)?;
            let baseline = read_source(original.path())?;
            let mut files = if let Some(version) = existing.and_then(|r| r.generation) {
                read_source(&meta.join(choice).join(version))?
            } else {
                baseline.clone()
            };
            files.insert(
                "AGENTS.md".into(),
                include_bytes!("../studio/author-guide.md").to_vec(),
            );
            files
                .entry("canvas.rs".into())
                .or_insert_with(|| Swatches::default().source().into_bytes());
            let stage = distribution::stage(&styles, &files).map_err(err)?;
            let record = Record {
                base: base.clone(),
                original: digest(&baseline),
                ..Record::default()
            };
            let dir = meta.join(&id);
            fs::create_dir(&dir).map_err(err)?;
            fs::rename(stage.path(), styles.join(&id)).map_err(err)?;
            workspace::atomic_write(
                &dir,
                "session.json",
                &serde_json::to_vec(&record).map_err(err)?,
            )?;
            (id, record)
        };
        let last = read_source(&styles.join(&id))?;
        let native = digest(&last) != record.original;
        let sample = read_sample(&meta.join(&id), &record);
        Ok(Self {
            root: root.into(),
            id,
            base,
            native,
            sample,
            verified: None,
            name: record.name.clone(),
            session: record.session.clone(),
            runtime: record.runtime.clone(),
            record,
            last,
            undo: VecDeque::new(),
        })
    }
    pub fn folder(&self) -> PathBuf {
        self.root.join("styles").join(&self.id)
    }
    pub(super) fn root(&self) -> &Path {
        &self.root
    }
    pub(super) fn style_key(&self) -> &str {
        if self.name.is_empty() {
            &self.base
        } else {
            &self.id
        }
    }
    fn meta(&self) -> PathBuf {
        self.root.join("creative").join(&self.id)
    }
    pub fn swatches(&self) -> Result<Swatches> {
        Swatches::read(&self.last)
    }
    pub fn native(&self) -> bool {
        self.native
    }
    pub fn suggested(&self) -> Option<&str> {
        let name = std::str::from_utf8(self.last.get(Path::new("STYLE_NAME.txt"))?)
            .ok()?
            .trim();
        (!name.is_empty() && name.chars().count() <= 48 && !name.chars().any(char::is_control))
            .then_some(name)
    }
    pub fn signature(&self) -> blake3::Hash {
        let mut hash = blake3::Hasher::new();
        for (name, bytes) in &self.last {
            if authored(name) {
                workspace::hash_input(&mut hash, name, bytes);
            }
        }
        hash.finalize()
    }
    fn changed(&mut self) {
        self.native = digest(&self.last) != self.record.original;
        self.verified = None;
        if !self.native {
            self.sample = None;
        }
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    fn commit(&mut self, next: Record) -> Result<()> {
        let dir = self.meta();
        distribution::directory(&dir).map_err(err)?;
        let bytes = serde_json::to_vec(&next).map_err(err)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err("Creative session metadata is too large".into());
        }
        workspace::atomic_write(&dir, "session.json", &bytes)?;
        self.record = next;
        Ok(())
    }
    pub fn session_for(&self, runtime: &str) -> Option<String> {
        if self.runtime.as_deref() == Some(runtime) {
            self.session.clone()
        } else {
            self.record.other_sessions.get(runtime).cloned()
        }
    }
    pub fn routing(&self, runtime: &str, defaults: &AgentRoutingPreferences) -> AgentRouting {
        let saved = self.record.routes.get(runtime);
        AgentRouting {
            preferred_runtime_id: Some(runtime.to_owned()),
            preferred_route: saved
                .or_else(|| defaults.routes.get(runtime))
                .cloned()
                .unwrap_or_default(),
            restore_session_id: saved.and_then(|_| self.session_for(runtime)),
        }
    }
    pub fn remember_route(&mut self, runtime: String, patch: &AgentRoutePatch) -> Result<()> {
        let session = self.session_for(&runtime);
        let mut next = self.record.clone();
        let route = next.routes.entry(runtime.clone()).or_default();
        *route = route.merged(patch);
        self.commit_chat(next, runtime, session)
    }
    pub fn remember(&mut self, runtime: String, session: Option<String>) -> Result<()> {
        if self.runtime.as_ref() == Some(&runtime) && self.session == session {
            return Ok(());
        }
        self.commit_chat(self.record.clone(), runtime, session)
    }
    fn commit_chat(
        &mut self,
        mut next: Record,
        runtime: String,
        session: Option<String>,
    ) -> Result<()> {
        if let (Some(previous), Some(id)) = (&self.runtime, &self.session) {
            next.other_sessions.insert(previous.clone(), id.clone());
        }
        next.other_sessions.remove(&runtime);
        next.runtime = Some(runtime.clone());
        next.session = session.clone();
        self.commit(next)?;
        self.runtime = Some(runtime);
        self.session = session;
        Ok(())
    }
    pub fn record_change(&mut self, files: Files) -> bool {
        if files == self.last {
            return false;
        }
        self.undo
            .push_back(std::mem::replace(&mut self.last, files));
        self.changed();
        while self.undo.len() > 24
            || self
                .undo
                .iter()
                .flat_map(|m| m.values())
                .map(Vec::len)
                .sum::<usize>()
                > 32 * 1024 * 1024
        {
            self.undo.pop_front();
        }
        true
    }
    pub fn scan(&mut self) -> Result<bool> {
        Ok(self.record_change(read_source(&self.folder())?))
    }
    pub fn inspect(folder: &Path) -> Result<Files> {
        read_source(folder)
    }
    pub fn paint(&mut self, dark: bool, index: usize, value: Option<u32>) -> Result<()> {
        self.scan()?;
        let mut colors = self.swatches()?;
        *colors.0[dark as usize]
            .get_mut(index)
            .ok_or("Unknown swatch")? = value;
        let code = colors.source();
        workspace::atomic_write(&self.folder(), "canvas.rs", code.as_bytes())?;
        let mut next = self.last.clone();
        next.insert("canvas.rs".into(), code.into_bytes());
        self.record_change(next);
        Ok(())
    }
    fn replace(&mut self, files: Files) -> Result<()> {
        let dir = self.folder();
        let stage = distribution::stage(dir.parent().unwrap(), &files).map_err(err)?;
        if read_source(&dir)? != self.last {
            return Err("The Agent is still editing. Try again when it finishes.".into());
        }
        let backup = tempfile::tempdir_in(self.meta()).map_err(err)?;
        let before = backup.path().join("previous");
        fs::rename(&dir, &before).map_err(err)?;
        if let Err(error) = fs::rename(stage.path(), &dir) {
            if fs::rename(&before, &dir).is_err() {
                let _ = backup.keep();
            }
            return Err(err(error));
        }
        self.last = files;
        self.changed();
        Ok(())
    }
    pub fn undo(&mut self) -> Result<()> {
        self.scan()?;
        let prev = self.undo.back().ok_or("Nothing to undo")?.clone();
        self.replace(prev)?;
        self.undo.pop_back();
        Ok(())
    }
    pub fn reset(&mut self) -> Result<()> {
        self.scan()?;
        let original = if let Some(g) = &self.record.generation {
            read_source(&self.meta().join(g))?
        } else {
            let stage = distribution::original(&self.root, &self.base).map_err(err)?;
            read_source(stage.path())?
        };
        self.replace(original)?;
        self.sample = read_sample(&self.meta(), &self.record);
        self.undo.clear();
        Ok(())
    }
    #[cfg(test)]
    pub fn save(&mut self, name: &str) -> Result<Saved> {
        self.publish(name, |_, _| Ok(()))
    }

    /// The generation pointer is committed last. A denied, outdated or failed
    /// native build must leave the last usable personal appearance untouched.
    pub fn publish(
        &mut self,
        name: &str,
        approve: impl FnOnce(&Saved, blake3::Hash) -> Result<()>,
    ) -> Result<Saved> {
        self.scan()?;
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 48 || name.chars().any(char::is_control) {
            return Err("Use a name of 1–48 characters".into());
        }
        let colors = self.swatches()?.over(self.sample.as_ref());
        let native = self.native();
        let meta = self.meta();
        let generation = format!("save-{}", uuid::Uuid::new_v4().simple());
        let stage = distribution::stage(&meta, &self.last).map_err(err)?;
        let mut next = self.record.clone();
        next.generation = Some(generation.clone());
        next.name = name.into();
        next.native = native;
        let item = Saved {
            id: self.id.clone(),
            base: self.base.clone(),
            name: name.into(),
            colors,
            native,
            generation: generation.clone(),
        };
        if native {
            approve(&item, self.signature())?;
        }
        fs::rename(stage.path(), meta.join(&generation)).map_err(err)?;
        if let Some(sample) = &self.sample {
            workspace::atomic_write(&meta, &format!("{generation}.board"), &sample.encode())?;
        }
        self.commit(next)?;
        self.name = name.into();
        Ok(item)
    }
}
