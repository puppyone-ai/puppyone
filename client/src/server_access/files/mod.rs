//! A remote folder as a file workspace, without a local checkout.
//! Shell, Git and publication each require their own authorization.
pub mod channel;
pub use channel::FilesClient;
use super::{
    ServerError,
    protocol::{Kind, Request, relative_path},
    connections::{FolderEvent, ServerConnections, runtime},
};
use crate::application::workspace::{Workspace, contracts::*, ports::*};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

/// Stable resource identity (`deviceFolderRootUri`): never a device name, a
/// local path, the online state or a connection.
pub fn storage(api: &str, account: &str, device: &str, folder: &str) -> Result<StorageId> {
    // `deviceFolderRootUri`: three IDs, and a deployment of the PuppyOne
    // family (or loopback development) with nothing else in its address.
    let id = |value: &str| uuid::Uuid::parse_str(value).is_ok() && value.len() == 36;
    if !(id(account) && id(device) && id(folder))
        || po_transport::auth::model::Environment::new(api, "https://puppyone.ai").is_err()
    {
        return Err(Error::from("Invalid remote folder"));
    }
    let api = url::Url::parse(api).map_err(|_| Error::from("Invalid deployment"))?;
    let authority = &api[url::Position::BeforeHost..url::Position::AfterPort];
    let path = [
        api.scheme(),
        api.path().trim_matches('/'),
        &account.to_lowercase(),
        &device.to_lowercase(),
        &folder.to_lowercase(),
    ]
    .join("/");
    StorageId::new(&format!("puppyone-device://{authority}/{path}/"))
}

/// Why the folder cannot be reached right now; the surface words it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    Online,
    Offline,
    Network,
    Busy,
    Identity,
    Session,
    Registration,
    Protocol,
    Revoked,
    Denied,
    /// This computer itself was removed from the account; sign in again.
    Removed,
}
impl Availability {
    pub fn of(error: &ServerError) -> Self {
        match (error.code.as_str(), error.status) {
            ("computer_removed", _) => Self::Removed,
            ("device_offline", _) => Self::Offline,
            ("device_busy", _) => Self::Busy,
            ("caller_identity", _) => Self::Identity,
            ("caller_session", _) => Self::Session,
            ("caller_protocol", _) => Self::Protocol,
            ("caller_registration", _) => Self::Registration,
            (
                "device_disconnected"
                | "device_timeout"
                | "network_unavailable"
                | "caller_network"
                | "tunnel_unavailable",
                _,
            )
            | (_, 0 | 502..=504) => Self::Network,
            ("folder_unavailable", 403 | 404) => Self::Revoked,
            (_, 401 | 403) => Self::Denied,
            _ => Self::Online,
        }
    }
    pub fn retryable(self) -> bool {
        matches!(
            self,
            Self::Network | Self::Busy | Self::Offline | Self::Registration
        )
    }
    /// Messages common to files, Agent sessions, and screen signaling.
    pub fn access_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Network => "hosts.access.network",
            Self::Busy => "hosts.access.busy",
            Self::Identity => "hosts.access.identity",
            Self::Session => "hosts.access.session",
            Self::Registration => "hosts.access.registration",
            Self::Protocol => "hosts.access.protocol",
            Self::Removed => "hosts.computerRemoved",
            Self::Offline | Self::Online | Self::Revoked | Self::Denied => return None,
        })
    }

    pub fn message(self, computer_name: &str) -> String {
        use crate::localization::{t, tf};
        match self {
            Self::Online => String::new(),
            Self::Offline => tf("hosts.folder.offline", &[("host", computer_name.into())]),
            Self::Revoked => t("hosts.folder.revoked").into(),
            Self::Denied => t("hosts.folder.denied").into(),
            _ => t(self.access_key().unwrap_or("hosts.access.network")).into(),
        }
    }
}

/// One folder on another computer, as opened from this one.
pub struct Opened {
    pub api: String,
    pub account: String,
    pub device: String,
    pub folder: String,
    pub name: String,
    /// The other computer's name, for "On {host}".
    pub computer_name: String,
    pub writable: bool,
}

/// One coalesced remote watch for every subscriber of the folder: the Server
/// allows only a few per connection.
type Slot = Weak<Mutex<Option<WatchEvent>>>;
#[derive(Default)]
struct Hub {
    sinks: Mutex<HashMap<uuid::Uuid, (Slot, Notify)>>,
    running: AtomicBool,
}

pub struct DeviceFolder {
    conditional_remove: AtomicBool,
    empty_remove: AtomicBool,
    servers: Arc<ServerConnections>,
    opened: Opened,
    descriptor: Descriptor,
    live: Arc<AtomicBool>,
    mutations: Mutex<()>,
    hub: Arc<Hub>,
    availability: Arc<Mutex<Availability>>,
}

/// Opens the folder: its root is listed once, so a computer that cannot
/// serve it fails here rather than in the workbench.
pub fn open(
    servers: Arc<ServerConnections>,
    opened: Opened,
) -> Result<(Arc<Workspace>, Vec<crate::model::Node>)> {
    let workspace = workspace(servers, opened)?;
    let root = workspace.list(Path::new(""))?;
    Ok((workspace, root))
}

/// Bind the same authorized provider without a redundant root listing. The first
/// real operation still passes through the Server's per-folder permission checks.
pub fn workspace(servers: Arc<ServerConnections>, opened: Opened) -> Result<Arc<Workspace>> {
    let writable = opened.writable;
    let descriptor = Descriptor {
        storage: storage(&opened.api, &opened.account, &opened.device, &opened.folder)?,
        name: opened.name.clone(),
        local_root: None,
        limits: Limits::CLOUD,
        capabilities: Capabilities {
            read: true,
            write: writable,
            create: writable,
            rename: writable,
            remove: writable,
            move_entry: writable,
            watch: true,
            preview: true,
            ..Default::default()
        },
    };
    servers
        .bind_folder(&opened.device, &opened.folder)
        .map_err(|_| {
            Error::new(
                ErrorKind::PermissionDenied,
                crate::localization::t("hosts.folder.denied"),
            )
        })?;
    let provider = Arc::new(DeviceFolder {
        conditional_remove: AtomicBool::new(false),
        empty_remove: AtomicBool::new(false),
        servers,
        opened,
        descriptor,
        live: Arc::new(AtomicBool::new(true)),
        mutations: Mutex::new(()),
        hub: Arc::default(),
        availability: Arc::new(Mutex::new(Availability::Online)),
    });
    Workspace::from_provider(provider)
}

fn wire(path: &RelativePath) -> Result<String> {
    let text = path
        .as_path()
        .to_str()
        .ok_or_else(|| Error::from("Invalid remote folder path"))?
        .replace(std::path::MAIN_SEPARATOR, "/");
    relative_path(&text, true).map_err(|_| Error::from("Invalid remote folder path"))
}
fn child(parent: &RelativePath, name: &str) -> Result<RelativePath> {
    if !crate::platform::fs::accepts_shared_component(name) || name.eq_ignore_ascii_case(".git") {
        return Err(Error::from("Invalid file name"));
    }
    RelativePath::new(&parent.as_path().join(name))
}

/// Encoding is local revision metadata. Only the SHA-256 is sent to the Server.
/// An older UTF-8 snapshot stores just the digest.
#[derive(serde::Serialize, serde::Deserialize)]
struct FileVersion {
    hash: String,
    encoding: TextEncoding,
    bom: bool,
    line_ending: LineEnding,
}
impl FileVersion {
    fn parse(base: &Revision) -> Result<Self> {
        let invalid = || Error::from("Reload this remote file before saving.");
        let version = if base.0.len() == 64 {
            Self {
                hash: base.0.clone(),
                encoding: TextEncoding::Utf8,
                bom: false,
                line_ending: LineEnding::Lf,
            }
        } else {
            serde_json::from_str(&base.0).map_err(|_| invalid())?
        };
        if version.hash.len() != 64
            || !version
                .hash
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(invalid());
        }
        Ok(version)
    }

    fn snapshot(self, text: String) -> Result<TextSnapshot> {
        let revision =
            serde_json::to_string(&self).map_err(|_| Error::from("Invalid file revision"))?;
        Ok(TextSnapshot {
            text,
            revision: Revision(revision),
            encoding: self.encoding,
            line_ending: self.line_ending,
        })
    }
}

impl DeviceFolder {
    fn listing(&self, path: &RelativePath, strict: bool) -> Result<Vec<Entry>> {
        let result = self.call(Request::List { path: wire(path)? })?;
        self.empty_remove.store(
            result["remove_empty_dir"].as_bool() == Some(true),
            Ordering::Release,
        );
        if strict && result["incomplete"].as_bool() == Some(true) {
            return Err(Error::unsupported());
        }
        self.conditional_remove.store(
            result["remove_if_revision"].as_bool() == Some(true),
            Ordering::Release,
        );
        let entries = result["entries"]
            .as_array()
            .filter(|e| e.len() <= self.descriptor.limits.directory_entries)
            .ok_or_else(|| Error::from("Invalid remote directory"))?;
        let mut names = std::collections::HashSet::new();
        entries
            .iter()
            .map(|item| {
                let entry: super::protocol::Entry = serde_json::from_value(item.clone())
                    .map_err(|_| Error::from("Invalid remote directory entry"))?;
                if !names.insert(crate::platform::fs::fold_path_key(entry.name.clone())) {
                    return Err(Error::new(
                        ErrorKind::InvalidData,
                        "Remote file names collide on this computer.",
                    ));
                }
                let folder = entry.kind == Kind::Directory;
                let modified_ms = entry
                    .modified_ns
                    .parse::<i128>()
                    .ok()
                    .map(|ns| (ns / 1_000_000) as i64);
                Ok(Entry {
                    path: child(path, &entry.name)?,
                    name: entry.name,
                    folder,
                    size: (!folder).then_some(entry.size),
                    modified_ms,
                    empty: None,
                })
            })
            .collect()
    }
    fn error(&self, error: ServerError) -> Error {
        if error.outcome_unknown {
            return Error::new(
                ErrorKind::OutcomeUnknown,
                "The other computer did not confirm this change. Check the folder before trying again.",
            );
        }
        let availability = Availability::of(&error);
        if availability != Availability::Online {
            *self.availability.lock().unwrap() = availability;
            let kind = if availability.retryable() || availability == Availability::Protocol {
                ErrorKind::Io
            } else {
                ErrorKind::PermissionDenied
            };
            return Error::new(kind, availability.message(&self.opened.computer_name));
        }
        // The host rejected this entry, not the stat capability. Unsupported
        // would retry the same read, while InvalidInput would raise a modal.
        if error.code == "unsupported_file" {
            let limit = super::protocol::MAX_FILE_BYTES / (1024 * 1024);
            return Error::new(
                ErrorKind::InvalidData,
                crate::localization::tf(
                    "native.workspace.remoteFileUnsupported",
                    &[("limit", limit.to_string().into())],
                ),
            );
        }
        let kind = match error.status {
            404 => ErrorKind::NotFound,
            409 => ErrorKind::AlreadyExists,
            401 | 403 => ErrorKind::PermissionDenied,
            413 => ErrorKind::Unsupported,
            _ => ErrorKind::InvalidInput,
        };
        Error::new(kind, error.code)
    }
    fn call(&self, request: Request) -> Result<serde_json::Value> {
        self.check()?;
        let outcome = runtime().block_on(self.servers.request(&self.opened.folder, &request));
        self.check()?;
        match outcome {
            Ok(value) => {
                *self.availability.lock().unwrap() = Availability::Online;
                Ok(value)
            }
            Err(error) => Err(self.error(error)),
        }
    }
    fn mutate(&self, request: Request) -> Result<serde_json::Value> {
        let _serial = self.mutations.lock().unwrap();
        if !self.descriptor.capabilities.write {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                crate::localization::t("hosts.folder.readOnly"),
            ));
        }
        self.call(request)
    }
    fn check(&self) -> Result<()> {
        if self.live.load(Ordering::Acquire) && self.servers.check_login().is_ok() {
            Ok(())
        } else {
            Err(Error::new(
                ErrorKind::StaleLease,
                "Remote folder session changed. Reopen it.",
            ))
        }
    }
    fn read_bytes(&self, path: &RelativePath) -> Result<(Vec<u8>, String)> {
        let result = self.call(Request::Read { path: wire(path)? })?;
        let revision = result["revision"].as_str().unwrap_or_default().to_owned();
        if revision.len() != 64 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::from("Invalid remote file revision"));
        }
        let content = result["content_base64"]
            .as_str()
            .ok_or_else(|| Error::from("Missing remote file content"))?;
        let bytes = STANDARD
            .decode(content)
            .map_err(|_| Error::from("Invalid remote file"))?;
        if bytes.len() > super::protocol::MAX_FILE_BYTES as usize
            || po_transport::protocol::revision(&bytes) != revision
        {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "Remote file content does not match its revision.",
            ));
        }
        Ok((bytes, revision))
    }
    /// How reachable the folder was at its last request or watch event.
    pub fn availability(&self) -> Availability {
        *self.availability.lock().unwrap()
    }
    fn subscribe(&self, notify: Notify) -> Result<WatchSubscription> {
        self.check()?;
        // Revalidate after registration: something may have changed between
        // the read and the watch.
        let events = Arc::new(Mutex::new(Some(WatchEvent::Invalidated)));
        let id = uuid::Uuid::new_v4();
        self.hub
            .sinks
            .lock()
            .unwrap()
            .insert(id, (Arc::downgrade(&events), notify.clone()));
        notify();
        if !self.hub.running.swap(true, Ordering::AcqRel) {
            let (hub, servers, live) = (self.hub.clone(), self.servers.clone(), self.live.clone());
            let (folder, computer_name) = (
                self.opened.folder.clone(),
                self.opened.computer_name.clone(),
            );
            let availability = self.availability.clone();
            runtime().spawn(async move {
                let deliver = |event: WatchEvent| {
                    let mut sinks = hub.sinks.lock().unwrap();
                    sinks.retain(|_, (slot, _)| slot.strong_count() > 0);
                    for (slot, notify) in sinks.values() {
                        if let Some(slot) = slot.upgrade() {
                            // An event not read yet joins the next one.
                            let mut pending = slot.lock().unwrap();
                            *pending = Some(match pending.take() {
                                Some(earlier) => earlier.coalesce(event.clone()),
                                None => event.clone(),
                            });
                            drop(pending);
                            notify();
                        }
                    }
                    !sinks.is_empty() && live.load(Ordering::Acquire)
                };
                servers
                    .watch(&folder, |event| match event {
                        FolderEvent::Change { paths, reset } => {
                            *availability.lock().unwrap() = Availability::Online;
                            deliver(changed(&paths, reset))
                        }
                        FolderEvent::Offline(code) => {
                            let mut kind = Availability::of(&ServerError::new(&code));
                            if kind == Availability::Online {
                                kind = Availability::Network;
                            }
                            *availability.lock().unwrap() = kind;
                            deliver(WatchEvent::Failed(Error::new(
                                ErrorKind::Io,
                                kind.message(&computer_name),
                            )))
                        }
                        FolderEvent::Unavailable(error) => {
                            let kind = Availability::of(&error);
                            let kind = if kind == Availability::Online {
                                Availability::Denied
                            } else {
                                kind
                            };
                            *availability.lock().unwrap() = kind;
                            deliver(WatchEvent::Failed(Error::new(
                                ErrorKind::PermissionDenied,
                                kind.message(&computer_name),
                            )));
                            false
                        }
                    })
                    .await;
                hub.running.store(false, Ordering::Release);
            });
        }
        let hub = self.hub.clone();
        Ok(WatchSubscription {
            events,
            cancel: WatchCancellation::new(move || {
                hub.sinks.lock().unwrap().remove(&id);
            }),
        })
    }
}
impl Drop for DeviceFolder {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Release);
    }
}
impl DataPort for DeviceFolder {
    fn read_bytes_for_transfer(&self, path: &RelativePath) -> Result<Arc<[u8]>> {
        self.read_bytes(path).map(|(bytes, _)| bytes.into())
    }
    fn create_bytes(&self, path: &RelativePath, bytes: &[u8]) -> Result<()> {
        let receipt = self.mutate(Request::Write {
            path: wire(path)?,
            content_base64: STANDARD.encode(bytes),
            expected_revision: Some(None),
        })?;
        if receipt["revision"].as_str() != Some(&po_transport::protocol::revision(bytes))
            || receipt["size"].as_u64() != Some(bytes.len() as u64)
        {
            return Err(Error::new(
                ErrorKind::OutcomeUnknown,
                "Unverified file creation",
            ));
        }
        Ok(())
    }
    fn supports_conditional_remove(&self) -> bool {
        self.conditional_remove.load(Ordering::Acquire)
    }
    fn remove_if_revision(&self, path: &RelativePath, revision: &str) -> Result<()> {
        if !self.supports_conditional_remove() {
            return Err(Error::unsupported());
        }
        let receipt = self.mutate(Request::RemoveIfRevision {
            path: wire(path)?,
            expected_revision: revision.to_owned(),
        })?;
        if receipt["removed_revision"].as_str() != Some(revision) {
            return Err(Error::new(
                ErrorKind::OutcomeUnknown,
                "Unverified source removal",
            ));
        }
        Ok(())
    }

    fn workspace_target(&self) -> Option<crate::application::computers::WorkspaceTarget> {
        Some(crate::application::computers::WorkspaceTarget::Remote {
            device_id: self.opened.device.clone(),
            folder_id: self.opened.folder.clone(),
        })
    }
    fn descriptor(&self) -> Descriptor {
        self.descriptor.clone()
    }
    fn check_authority(&self) -> Result<()> {
        self.check()
    }
    fn revoke(&self) {
        self.live.store(false, Ordering::Release);
        self.hub.sinks.lock().unwrap().clear();
    }
    fn list(&self, path: &RelativePath) -> Result<Vec<Entry>> {
        self.listing(path, false)
    }
    fn list_for_transfer(&self, path: &RelativePath) -> Result<Vec<Entry>> {
        self.listing(path, true)
    }
    fn supports_empty_remove(&self) -> bool {
        self.empty_remove.load(Ordering::Acquire)
    }
    fn remove_empty_dir(&self, path: &RelativePath) -> Result<()> {
        if !self.supports_empty_remove() {
            return Err(Error::unsupported());
        }
        let result = self.mutate(Request::RemoveEmptyDir { path: wire(path)? })?;
        if result["removed_empty_dir"].as_bool() != Some(true) {
            return Err(Error::new(
                ErrorKind::OutcomeUnknown,
                "Unconfirmed directory removal",
            ));
        }
        Ok(())
    }
    fn create(
        &self,
        parent: &RelativePath,
        name: &str,
        folder: bool,
        text: &str,
    ) -> Result<RelativePath> {
        let path = child(parent, name)?;
        let request = if folder {
            Request::Mkdir { path: wire(&path)? }
        } else {
            Request::Write {
                path: wire(&path)?,
                content_base64: STANDARD.encode(text.as_bytes()),
                expected_revision: Some(None),
            }
        };
        self.mutate(request)?;
        Ok(path)
    }
    fn rename(&self, path: &RelativePath, name: &str) -> Result<RelativePath> {
        if path.is_root() {
            return Err(Error::from("The folder itself cannot be renamed here"));
        }
        let parent = RelativePath::new(path.as_path().parent().unwrap_or(Path::new("")))?;
        let destination = child(&parent, name)?;
        self.mutate(Request::Move {
            path: wire(path)?,
            destination: wire(&destination)?,
        })?;
        Ok(destination)
    }
    fn move_entry(&self, from: &RelativePath, folder: &RelativePath) -> Result<RelativePath> {
        let name = from
            .as_path()
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(|| Error::from("The folder itself cannot be moved"))?;
        let destination = child(folder, name)?;
        if destination == *from || destination.as_path().starts_with(from.as_path()) {
            return Err(Error::from("An entry cannot move into itself"));
        }
        self.mutate(Request::Move {
            path: wire(from)?,
            destination: wire(&destination)?,
        })?;
        Ok(destination)
    }
    fn remove(&self, path: &RelativePath) -> Result<()> {
        if path.is_root() {
            return Err(Error::from("The folder itself cannot be deleted here"));
        }
        self.mutate(Request::Remove { path: wire(path)? })
            .map(|_| ())
    }
}
impl DocumentStoragePort for DeviceFolder {
    fn read(&self, path: &RelativePath) -> Result<TextSnapshot> {
        let (bytes, revision) = self.read_bytes(path)?;
        let (text, encoding, bom, line_ending) =
            crate::application::workspace::local::decode_text_bytes(&bytes)?;
        FileVersion {
            hash: revision,
            encoding,
            bom,
            line_ending,
        }
        .snapshot(text)
    }
    fn write(&self, path: &RelativePath, base: &Revision, text: &str) -> Result<WriteResult> {
        self.write_normalized(path, base, text, FileVersion::parse(base)?.line_ending)
    }
    fn write_normalized(
        &self,
        path: &RelativePath,
        base: &Revision,
        text: &str,
        line_ending: LineEnding,
    ) -> Result<WriteResult> {
        let version = FileVersion::parse(base)?;
        let encoded = crate::application::workspace::local::encode_with_roundtrip_guard(
            text,
            version.encoding,
            version.bom,
            line_ending,
        )?;
        if encoded.len() > super::protocol::MAX_FILE_BYTES as usize {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Remote file exceeds the size limit",
            ));
        }
        let outcome = self.mutate(Request::Write {
            path: wire(path)?,
            content_base64: STANDARD.encode(&encoded),
            expected_revision: Some(Some(version.hash.clone())),
        });
        match outcome {
            Ok(result) => {
                let hash = po_transport::protocol::revision(&encoded);
                if result["revision"].as_str() != Some(&hash) {
                    return Err(Error::new(
                        ErrorKind::OutcomeUnknown,
                        "The other computer did not confirm the saved revision. Reload before retrying.",
                    ));
                }
                FileVersion {
                    hash,
                    line_ending,
                    ..version
                }
                .snapshot(text.to_owned())
                .map(WriteResult::Saved)
            }
            // Keep the draft when the other computer itself is unavailable.
            Err(error) if error.kind == ErrorKind::AlreadyExists => {
                self.read(path).map(WriteResult::Conflict)
            }
            Err(error) => Err(error),
        }
    }
}
impl ResourcePort for DeviceFolder {
    fn preview(&self, path: &RelativePath) -> Result<PreviewData> {
        let (bytes, _) = self.read_bytes(path)?;
        let name = path.as_path().to_string_lossy();
        Ok(PreviewData::Bytes {
            mime: crate::formats::preferred_mime(&name)
                .unwrap_or("application/octet-stream")
                .into(),
            bytes: bytes.into(),
        })
    }
    fn platform_path(&self, _: &RelativePath) -> Result<PathBuf> {
        Err(Error::unsupported())
    }
    fn stat_entry(&self, path: &RelativePath) -> Result<EntryStat> {
        let (bytes, _) = self.read_bytes(path)?;
        Ok(EntryStat {
            size: bytes.len() as u64,
            is_file: true,
            readonly: !self.descriptor.capabilities.write,
        })
    }
    fn read_head(&self, path: &RelativePath, max_bytes: usize) -> Result<Vec<u8>> {
        let (mut bytes, _) = self.read_bytes(path)?;
        bytes.truncate(max_bytes);
        Ok(bytes)
    }
}
/// A change the other computer named: only its paths, unless it asks for a
/// rescan, names none, or names one that is not a folder path.
fn changed(paths: &[String], reset: bool) -> WatchEvent {
    if reset || paths.is_empty() || paths.len() > 256 {
        return WatchEvent::Invalidated;
    }
    let mut named = Vec::new();
    for path in paths {
        if relative_path(path, false).as_ref() != Ok(path) {
            return WatchEvent::Invalidated;
        }
        let Ok(path) = RelativePath::new(Path::new(path)) else {
            return WatchEvent::Invalidated;
        };
        if !named.contains(&path) {
            named.push(path);
        }
    }
    WatchEvent::Changed(named)
}
impl ResourceWatchPort for DeviceFolder {
    fn watch(&self, _: &RelativePath, _: &Revision, notify: Notify) -> Result<WatchSubscription> {
        self.subscribe(notify)
    }
    fn watch_root(&self, notify: Notify) -> Result<WatchSubscription> {
        self.subscribe(notify)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/integration/po_client/server_access/files/mod.rs"]
mod integration_tests;
