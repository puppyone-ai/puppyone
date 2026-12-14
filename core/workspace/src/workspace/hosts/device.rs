//! A folder on another of the owner's computers as a workspace
//! (`deviceDataPort.ts`): files only, through the access side. It has no
//! local checkout, and no Shell, Git, external app or implicit Cloud
//! publication of its own; what may run there is the host's to allow.
use super::{
    lines::HostError,
    protocol::{Kind, Request, relative_path},
    remote::{FolderEvent, Hosts, runtime},
};
use crate::workspace::{Workspace, contracts::*, ports::*};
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
        || crate::cloud::auth::model::Environment::new(api, "https://puppyone.ai").is_err()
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
    Revoked,
    Denied,
    /// This computer itself was removed from the account; sign in again.
    Removed,
}
impl Availability {
    pub fn of(error: &HostError) -> Self {
        match (error.code.as_str(), error.status) {
            ("computer_removed", _) => Self::Removed,
            (
                "device_offline"
                | "device_disconnected"
                | "device_timeout"
                | "device_busy"
                | "network_unavailable",
                _,
            )
            | (_, 0 | 502 | 503 | 504) => Self::Offline,
            ("folder_unavailable", 403 | 404) => Self::Revoked,
            (_, 401 | 403) => Self::Denied,
            _ => Self::Online,
        }
    }
    pub fn message(self, host: &str) -> String {
        use crate::localization::{t, tf};
        match self {
            Self::Online => String::new(),
            Self::Offline => tf("hosts.folder.offline", &[("host", host.into())]),
            Self::Revoked => t("hosts.folder.revoked").into(),
            Self::Denied => t("hosts.folder.denied").into(),
            Self::Removed => t("hosts.computerRemoved").into(),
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
    pub host: String,
    pub writable: bool,
}

/// One coalesced remote watch for every subscriber of the folder: the host
/// allows only a few per connection.
type Slot = Weak<Mutex<Option<WatchEvent>>>;
#[derive(Default)]
struct Hub {
    sinks: Mutex<HashMap<uuid::Uuid, (Slot, Notify)>>,
    running: AtomicBool,
}

pub struct DeviceFolder {
    hosts: Arc<Hosts>,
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
    hosts: Arc<Hosts>,
    opened: Opened,
) -> Result<(Arc<Workspace>, Vec<crate::model::Node>)> {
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
    hosts
        .bind_folder(&opened.device, &opened.folder)
        .map_err(|_| {
            Error::new(
                ErrorKind::PermissionDenied,
                crate::localization::t("hosts.folder.denied"),
            )
        })?;
    let provider = Arc::new(DeviceFolder {
        hosts,
        opened,
        descriptor,
        live: Arc::new(AtomicBool::new(true)),
        mutations: Mutex::new(()),
        hub: Arc::default(),
        availability: Arc::new(Mutex::new(Availability::Online)),
    });
    let workspace = Workspace::from_provider(provider)?;
    let root = workspace.list(Path::new(""))?;
    Ok((workspace, root))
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

/// Encoding is local revision metadata. Only the SHA-256 is sent to the Host.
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
    fn error(&self, error: HostError) -> Error {
        if error.outcome_unknown {
            return Error::new(
                ErrorKind::OutcomeUnknown,
                "The other computer did not confirm this change. Check the folder before trying again.",
            );
        }
        let availability = Availability::of(&error);
        if availability != Availability::Online {
            *self.availability.lock().unwrap() = availability;
            let kind = match availability {
                Availability::Offline => ErrorKind::Io,
                _ => ErrorKind::PermissionDenied,
            };
            return Error::new(kind, availability.message(&self.opened.host));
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
        let outcome = runtime().block_on(self.hosts.request(&self.opened.folder, &request));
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
        if self.live.load(Ordering::Acquire) {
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
            || super::files::revision(&bytes) != revision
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
            let (hub, hosts, live) = (self.hub.clone(), self.hosts.clone(), self.live.clone());
            let (folder, host) = (self.opened.folder.clone(), self.opened.host.clone());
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
                hosts
                    .watch(&folder, |event| match event {
                        FolderEvent::Change { paths, reset } => {
                            *availability.lock().unwrap() = Availability::Online;
                            deliver(changed(&paths, reset))
                        }
                        FolderEvent::Offline(_) => {
                            *availability.lock().unwrap() = Availability::Offline;
                            deliver(WatchEvent::Failed(Error::new(
                                ErrorKind::Io,
                                Availability::Offline.message(&host),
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
                                kind.message(&host),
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
    fn workspace_target(&self) -> Option<crate::workspace::machine::WorkspaceTarget> {
        Some(crate::workspace::machine::WorkspaceTarget::Remote {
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
        let result = self.call(Request::List { path: wire(path)? })?;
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
            crate::workspace::local::decode_text_bytes(&bytes)?;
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
        let encoded = crate::workspace::local::encode_with_roundtrip_guard(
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
                let hash = super::files::revision(&encoded);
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
mod integration_tests {
    use super::super::testing::{ACCOUNT, DEVICE, FOLDER, fake};
    use super::*;
    use std::time::Duration;

    /// `deviceFolderRootUri`: one identity per account, device, folder and
    /// deployment, the same however the deployment is written; anything
    /// that is not an ID, an address outside the PuppyOne family or one
    /// carrying credentials is refused, and so is a path out of the folder.
    #[test]
    fn a_remote_folder_identity_is_stable_and_refuses_what_is_not_one() {
        const OTHER: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
        let api = "https://api.puppyone.ai/api/v1";
        let root = storage(api, ACCOUNT, DEVICE, FOLDER).unwrap();
        assert_eq!(
            storage(&format!("{api}/"), ACCOUNT, DEVICE, FOLDER).unwrap(),
            root
        );
        for changed in [
            storage(api, OTHER, DEVICE, FOLDER),
            storage(api, ACCOUNT, OTHER, FOLDER),
            storage(api, ACCOUNT, DEVICE, OTHER),
            storage("http://localhost:9090/api/v1", ACCOUNT, DEVICE, FOLDER),
        ] {
            assert_ne!(changed.unwrap(), root);
        }
        for refused in [
            storage(api, ACCOUNT, DEVICE, "a/b"),
            storage("http://169.254.169.254/api/v1", ACCOUNT, DEVICE, FOLDER),
            storage(
                "https://user:pass@api.puppyone.ai/api/v1",
                ACCOUNT,
                DEVICE,
                FOLDER,
            ),
        ] {
            assert!(refused.is_err());
        }
        for escape in ["../other/secret", "/etc/passwd"] {
            assert!(RelativePath::new(Path::new(escape)).is_err(), "{escape}");
        }
    }

    /// A change hands the workbench only the paths it names, so only their
    /// listings are read again; a rescan, a change naming nothing or a name
    /// that is not a folder path drops everything.
    #[test]
    fn a_change_names_its_paths_and_a_rescan_drops_everything() {
        let named = changed(
            &["docs/a.md".into(), "docs/a.md".into(), "other".into()],
            false,
        );
        assert!(matches!(&named, WatchEvent::Changed(paths)
            if paths.iter().map(|p| p.as_path()).eq([Path::new("docs/a.md"), Path::new("other")])));
        for everything in [
            changed(&["a.md".into()], true),
            changed(&[], false),
            changed(&["../outside.md".into()], false),
        ] {
            assert!(
                matches!(everything, WatchEvent::Invalidated),
                "{everything:?}"
            );
        }
        // An event not read yet joins the next one.
        let joined = changed(&["a.md".into()], false).coalesce(changed(&["b.md".into()], false));
        assert!(matches!(joined, WatchEvent::Changed(paths) if paths.len() == 2));
    }

    /// A remote folder in the editor's terms: list, read, save with its
    /// revision, a conflict when the other computer changed it first, the
    /// usual file operations, a change notification, and an offline
    /// computer worded for the person.
    #[test]
    fn a_folder_on_another_computer_reads_saves_and_watches_like_a_workspace() {
        let temp = tempfile::tempdir().unwrap();
        let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
        std::fs::write(root.join("note.md"), "hello").unwrap();
        let cloud = fake(root.clone());
        let hosts = Hosts::new(cloud.clone());
        let (workspace, listed) = open(
            hosts.clone(),
            Opened {
                api: "https://api.puppyone.ai/api/v1".into(),
                account: ACCOUNT.into(),
                device: DEVICE.into(),
                folder: FOLDER.into(),
                name: "notes".into(),
                host: "Studio Mac".into(),
                writable: true,
            },
        )
        .unwrap();
        assert_eq!(listed.len(), 1);
        assert!(workspace.matches_remote(DEVICE, &FOLDER.to_uppercase()));
        assert!(!workspace.matches_remote(FOLDER, DEVICE));
        std::fs::write(root.join("windows.txt"), "old\r\n").unwrap();
        let win = workspace.read(Path::new("windows.txt")).unwrap();
        let saved = workspace.save(&win, "new\nline\n").unwrap();
        assert_eq!(saved.document.line_ending, LineEnding::Crlf);
        assert_eq!(
            std::fs::read(root.join("windows.txt")).unwrap(),
            b"new\r\nline\r\n"
        );
        for (name, encoding, bom) in [
            ("中文.txt", TextEncoding::Utf8, true),
            ("little.txt", TextEncoding::Utf16Le, true),
            ("big.txt", TextEncoding::Utf16Be, true),
            ("legacy.txt", TextEncoding::Gb18030, false),
        ] {
            let encode = |text| {
                crate::workspace::local::encode_with_roundtrip_guard(
                    text,
                    encoding,
                    bom,
                    LineEnding::Crlf,
                )
                .unwrap()
            };
            std::fs::write(root.join(name), encode("旧文件\n")).unwrap();
            let original = workspace.read(Path::new(name)).unwrap();
            assert_eq!(original.text, "旧文件\n");
            let saved = workspace.save(&original, "新内容\n").unwrap();
            workspace.save(&saved.document, "第二次\n").unwrap();
            assert_eq!(std::fs::read(root.join(name)).unwrap(), encode("第二次\n"));
        }
        let document = workspace.read(Path::new("note.md")).unwrap();
        assert_eq!(
            document.identity.storage.as_str(),
            format!("puppyone-device://api.puppyone.ai/https/api/v1/{ACCOUNT}/{DEVICE}/{FOLDER}/")
        );
        assert_eq!(document.text, "hello");
        let saved = workspace.save(&document, "hello there").unwrap();
        assert!(!saved.updated);
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "hello there"
        );
        // Changed on the other computer since: not overwritten.
        std::fs::write(root.join("note.md"), "theirs").unwrap();
        let conflict = workspace.save(&saved.document, "mine").unwrap();
        assert!(conflict.updated);
        assert_eq!(conflict.document.text, "theirs");
        assert_eq!(
            std::fs::read_to_string(root.join("note.md")).unwrap(),
            "theirs"
        );
        let created = workspace
            .create_entry(Path::new(""), "drafts", true, "")
            .unwrap();
        assert!(root.join(&created).is_dir());
        let renamed = workspace
            .rename_entry(Path::new("note.md"), "renamed.md")
            .unwrap();
        assert!(root.join(&renamed).is_file());
        workspace.remove_entry(&renamed).unwrap();
        assert!(!root.join("renamed.md").exists());
        let (tx, rx) = std::sync::mpsc::channel();
        let subscription = workspace
            .watch_root(Arc::new(move || {
                let _ = tx.send(());
            }))
            .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        while subscription.next().is_some() {}
        std::fs::write(root.join("other.md"), "x").unwrap();
        // The path the other computer names (or a rescan that covers it).
        let mut seen = false;
        for _ in 0..20 {
            if rx.recv_timeout(Duration::from_secs(5)).is_ok()
                && match subscription.next() {
                    Some(WatchEvent::Changed(paths)) => {
                        paths.iter().any(|p| p.as_path() == Path::new("other.md"))
                    }
                    Some(WatchEvent::Invalidated) => true,
                    _ => false,
                }
            {
                seen = true;
                break;
            }
        }
        assert!(seen);
        drop(subscription);
        hosts.close(FOLDER);
        *cloud.online.lock().unwrap() = false;
        let offline = workspace.list(Path::new("")).unwrap_err();
        assert_eq!(offline.kind, ErrorKind::Io);
        assert!(offline.detail.contains("Studio Mac"), "{}", offline.detail);
        // A changed session ends what was admitted under the old one.
        workspace.revoke();
        assert!(!workspace.matches_remote(DEVICE, FOLDER));
        let stale = workspace.list(Path::new("")).unwrap_err();
        assert_eq!(stale.kind, ErrorKind::StaleLease);
        // No local path ever stands for a file on another computer.
        assert!(workspace.absolute(Path::new("note.md")).is_err());
    }
}
