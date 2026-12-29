//! The last picture of each computer and phone, kept between launches. Without
//! it the page with every device is empty until each screen has been opened
//! again.
//!
//! One small private file per device, in a folder of the account that saw it.
//! It goes when the screen is switched off, access is lost, the device leaves
//! or the account signs out. Another account never reads it.
use super::{MachineScreen, ScreenSurface, Seen};
use crate::features::cloud::account;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use gpui::{App, AppContext as _, Context, Task};
use po_client::application::computers::ConnectionTarget;
use po_client::cloud_access::account::{Status, model::Binding};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// A picture this old says nothing about the computer any more.
const KEEP_MS: i64 = 60 * 24 * 60 * 60 * 1_000;

#[derive(Serialize, Deserialize)]
pub(crate) struct Saved {
    pub(crate) kind: String,
    pub(crate) id: String,
    pub(crate) at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    display: Option<String>,
    png: String,
}

/// Files change in the order of the calls, off the main thread.
enum Change {
    Save {
        path: PathBuf,
        surface: ScreenSurface,
        saved: Saved,
    },
    Remove(PathBuf),
    Clear(PathBuf),
}

impl Change {
    fn apply(self) {
        match self {
            Self::Save {
                path,
                surface,
                mut saved,
            } => {
                let Some(png) = surface.encode_png() else {
                    return;
                };
                saved.png = BASE64.encode(png);
                if let Err(error) = write(&path, &saved) {
                    crate::platform::diagnostics::info(
                        "screen.still.write",
                        serde_json::json!({ "error": error.kind().to_string() }),
                    );
                }
            }
            Self::Remove(path) => {
                let _ = std::fs::remove_file(path);
            }
            Self::Clear(root) => {
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }
}

fn write(path: &Path, saved: &Saved) -> std::io::Result<()> {
    let folder = path.parent().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(folder)?;
    let mut file = tempfile::Builder::new()
        .prefix(".still-")
        .tempfile_in(folder)?;
    serde_json::to_writer(&mut file, saved)?;
    // `tempfile` creates it for this user only, and a rename keeps that.
    file.persist(path).map(|_| ()).map_err(|e| e.error)
}

fn short(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn parts(key: &ConnectionTarget) -> Option<(&'static str, &str)> {
    match key {
        ConnectionTarget::Local => None,
        ConnectionTarget::Cloud(id) => Some(("cloud", id)),
        ConnectionTarget::Remote(id) => Some(("remote", id)),
    }
}

/// Tests choose their own folder for what a window keeps.
#[cfg(test)]
pub(crate) struct KeepIn(pub(crate) PathBuf);
#[cfg(test)]
impl gpui::Global for KeepIn {}

pub(crate) struct Stills {
    root: Option<PathBuf>,
    /// This account's folder, once the account is known.
    folder: Option<PathBuf>,
    changes: async_channel::Sender<Change>,
    pending: async_channel::Receiver<Change>,
    load: Option<Task<()>>,
}

impl Stills {
    /// `name` is the folder below the app's own data.
    pub(crate) fn new(name: &str, cx: &App) -> Self {
        #[cfg(not(test))]
        let root = Some(crate::platform::data_dir().join(name));
        #[cfg(test)]
        let root = cx.try_global::<KeepIn>().map(|at| at.0.join(name));
        let (changes, pending) = async_channel::unbounded::<Change>();
        let work = pending.clone();
        cx.background_executor()
            .spawn(async move {
                while let Ok(change) = work.recv().await {
                    change.apply();
                }
            })
            .detach();
        Self {
            root,
            folder: None,
            changes,
            pending,
            load: None,
        }
    }

    #[cfg(test)]
    pub(super) fn keep_in(&mut self, root: PathBuf) {
        self.root = Some(root);
    }

    /// The folder of `owner` from now on, and what it holds, newest first.
    /// The pictures of anybody else go.
    pub(crate) fn open(
        &mut self,
        owner: &str,
        cx: &App,
    ) -> Option<Task<Vec<(ScreenSurface, Saved)>>> {
        let root = self.root.clone()?;
        let folder = root.join(short(owner));
        self.folder = Some(folder.clone());
        let now = crate::clock::now_ms();
        Some(cx.background_spawn(async move { read(&root, &folder, now) }))
    }

    fn path(&self, kind: &str, id: &str) -> Option<PathBuf> {
        let name = short(&format!("{kind}\n{id}"));
        Some(self.folder.as_ref()?.join(format!("{name}.json")))
    }

    pub(crate) fn save(
        &self,
        (kind, id): (&str, &str),
        surface: &ScreenSurface,
        at_ms: i64,
        display: Option<String>,
    ) {
        let Some(path) = self.path(kind, id) else {
            return;
        };
        let _ = self.changes.try_send(Change::Save {
            path,
            surface: surface.clone(),
            saved: Saved {
                kind: kind.into(),
                id: id.into(),
                at_ms,
                display,
                png: String::new(),
            },
        });
    }

    pub(crate) fn remove(&self, (kind, id): (&str, &str)) {
        if let Some(path) = self.path(kind, id) {
            let _ = self.changes.try_send(Change::Remove(path));
        }
    }

    /// The app is quitting: nothing else will run these.
    pub(crate) fn finish(&self) {
        while let Ok(change) = self.pending.try_recv() {
            change.apply();
        }
    }

    fn sign_out(&mut self) {
        self.load = None;
        self.folder = None;
        while self.pending.try_recv().is_ok() {}
        if let Some(root) = &self.root {
            let _ = std::fs::remove_dir_all(root);
            // Once more after a picture that is being written right now.
            let _ = self.changes.try_send(Change::Clear(root.clone()));
        }
    }
}

/// What an account kept, newest first. Files of other accounts and pictures
/// that are too old are removed on the way.
fn read(root: &Path, folder: &Path, now: i64) -> Vec<(ScreenSurface, Saved)> {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        if entry.path() != folder {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let mut kept = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let picture = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Saved>(&bytes).ok())
            .filter(|saved| now - saved.at_ms < KEEP_MS)
            .and_then(|mut saved| {
                let png = BASE64.decode(std::mem::take(&mut saved.png)).ok()?;
                Some((ScreenSurface::from_png(&png)?, saved))
            });
        match picture {
            Some(picture) => kept.push(picture),
            None => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    kept.sort_by_key(|(_, saved)| std::cmp::Reverse(saved.at_ms));
    kept
}

impl MachineScreen {
    /// Bring back what this account last saw. Nothing connects.
    pub(super) fn restore_stills(&mut self, cx: &mut Context<Self>) {
        let Some((_, binding)) = account::broker_and_binding(cx) else {
            if matches!(
                account::status(cx),
                Some(Status::SignedOut | Status::SigningOut)
            ) {
                self.stills.sign_out();
            }
            return;
        };
        self.restore_stills_of(binding, cx);
    }

    pub(super) fn restore_stills_of(&mut self, binding: Binding, cx: &mut Context<Self>) {
        let owner = format!("{}\n{}", binding.user, binding.environment.api());
        let Some(work) = self.stills.open(&owner, cx) else {
            return;
        };
        self.stills.load = Some(cx.spawn(async move |this, cx| {
            let kept = work.await;
            let _ = this.update(cx, |s, cx| {
                for (surface, saved) in kept {
                    let key = match saved.kind.as_str() {
                        "cloud" => ConnectionTarget::Cloud(saved.id),
                        "remote" => ConnectionTarget::Remote(saved.id),
                        _ => continue,
                    };
                    // What this window has seen since then is newer.
                    s.seen.entry(key).or_insert(Seen::Frame {
                        surface,
                        at_ms: saved.at_ms,
                        binding: binding.clone(),
                        display_id: saved.display,
                    });
                }
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/screen/integration/po_app/screen/stills.rs"]
mod integration_tests;
