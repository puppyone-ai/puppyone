//! SDK bytes are pinned by the installed build. Checking prerequisites never
//! uses the network. Only an explicit download or approved rebuild installs.
use super::{available, install, native_resources};
use crate::platform::{
    build_identity::{self, Channel},
    updates,
};
use flate2::read::GzDecoder;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const PART: u64 = 64 * 1024 * 1024;
const CANCELLED: &str = "Creative SDK setup cancelled";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Needs {
    pub bytes: u64,
    pub rust: bool,
    pending: bool,
}

impl Needs {
    pub fn missing(self) -> bool {
        self.bytes > 0 || self.rust || self.pending
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Progress {
    Download(u64, u64),
    Unpack,
    Rust,
    Verify,
}

pub struct Sdk {
    resources: PathBuf,
    compiler: Vec<u8>,
    digest: String,
    parts: Vec<(String, u64)>,
    channel: Channel,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        Err(CANCELLED.into())
    } else {
        Ok(())
    }
}

fn sha(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn parse_parts(data: &str) -> Result<Vec<(String, u64)>, String> {
    let mut parts = Vec::new();
    for line in data.lines() {
        let (key, size) = line.split_once(' ').ok_or("Invalid Creative SDK part")?;
        let size = size.parse::<u64>().map_err(err)?;
        if !sha(key) || !(1..=PART).contains(&size) || parts.len() >= 32 {
            return Err("Invalid Creative SDK download".into());
        }
        parts.push((key.to_owned(), size));
    }
    if parts.is_empty() {
        return Err("Empty Creative SDK download".into());
    }
    Ok(parts)
}

fn file_ok(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0)
}

impl Sdk {
    pub fn current() -> Result<Self, String> {
        Self::read(native_resources()?, build_identity::current().channel)
    }

    fn read(resources: PathBuf, channel: Channel) -> Result<Self, String> {
        let digest = fs::read_to_string(resources.join("native-ui-sdk.sha256"))
            .map_err(|_| "Native UI SDK missing from this build".to_owned())?;
        if !sha(&digest) {
            return Err("Invalid native UI SDK version".into());
        }
        let compiler = fs::read(resources.join("native-ui-rustc.txt")).map_err(err)?;
        let parts = match fs::read_to_string(resources.join("native-ui-sdk.parts")) {
            Ok(data) => parse_parts(&data)?,
            Err(e)
                if e.kind() == io::ErrorKind::NotFound
                    && file_ok(&resources.join("native-ui-sdk.tar.gz")) =>
            {
                vec![]
            }
            Err(e) => return Err(format!("Missing Creative SDK download information: {e}")),
        };
        Ok(Self {
            resources,
            compiler,
            digest,
            parts,
            channel,
        })
    }

    /// Local source runs and offline capture fixtures keep their existing paths.
    pub fn on_demand() -> bool {
        native_resources().is_ok_and(|r| r.join("native-ui-sdk.parts").exists())
            || build_identity::current().channel != Channel::Dev
    }

    fn directory(&self, cache: &Path) -> PathBuf {
        cache.join(format!("native-{}", self.digest))
    }

    fn valid(&self, dir: &Path) -> bool {
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir())
            || !file_ok(&dir.join("rustc.txt"))
            || !file_ok(&dir.join("externs.txt"))
            || fs::read(dir.join("rustc.txt")).ok().as_ref() != Some(&self.compiler)
        {
            return false;
        }
        let Ok(text) = fs::read_to_string(dir.join("externs.txt")) else {
            return false;
        };
        let mut required = vec![
            "gpui_kit",
            "po_ui_templates",
            "puppyone_ui",
            "puppyone_desktop",
        ];
        for line in text.lines() {
            let Some((name, file)) = line.split_once('=') else {
                return false;
            };
            let Some(i) = required.iter().position(|k| *k == name) else {
                return false;
            };
            if Path::new(file).file_name() != Some(file.as_ref()) || !file_ok(&dir.join(file)) {
                return false;
            }
            required.swap_remove(i);
        }
        required.is_empty()
    }

    pub fn needs(&self, cache: &Path, cancel: &AtomicBool) -> Result<Needs, String> {
        check(cancel)?;
        fs::create_dir_all(cache).map_err(err)?;
        let rust = !available(cache, &self.compiler, cancel);
        check(cancel)?;
        Ok(Needs {
            pending: self.directory(cache).join(".pending-link").exists(),
            bytes: if self.valid(&self.directory(cache)) {
                0
            } else {
                self.parts.iter().map(|p| p.1).sum()
            },
            rust,
        })
    }

    /// Resolve a previous installation or a bundled local SDK. Never download
    /// on app startup, a filesystem notification or an appearance selection.
    pub fn local(&self, cache: &Path, cancel: &AtomicBool) -> Result<PathBuf, String> {
        let dir = self.directory(cache);
        if self.valid(&dir) {
            return Ok(dir);
        }
        if !self.parts.is_empty() {
            return Err("Open Creative Mode to install this version's SDK".into());
        }
        self.unpack(
            cache,
            vec![self.resources.join("native-ui-sdk.tar.gz")],
            cancel,
        )
    }

    pub fn prepare(
        &self,
        cache: &Path,
        cancel: &AtomicBool,
        notify: impl Fn(Progress),
    ) -> Result<PathBuf, String> {
        check(cancel)?;
        fs::create_dir_all(cache).map_err(err)?;
        if !cache.symlink_metadata().map_err(err)?.is_dir() {
            return Err("Expected local Creative SDK directory".into());
        }
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(cache.join("native-install.lock"))
            .map_err(err)?;
        lock.try_lock()
            .map_err(|_| "Another Creative SDK installation is running")?;
        let needs = self.needs(cache, cancel)?;
        let kit = if needs.bytes > 0 {
            let partial = cache.join(format!(".sdk-{}", self.digest));
            fs::create_dir_all(&partial).map_err(err)?;
            if !partial.symlink_metadata().map_err(err)?.is_dir() {
                return Err("Invalid Creative SDK staging directory".into());
            }
            let files = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(err)?
                .block_on(self.download(&partial, cancel, &notify))?;
            notify(Progress::Unpack);
            let dir = self.unpack(cache, files, cancel)?;
            let _ = fs::remove_dir_all(partial);
            dir
        } else {
            self.local(cache, cancel)?
        };
        // An interrupted compiler install or missing system linker must not
        // turn a completed transfer into a ready-to-use environment.
        let pending = kit.join(".pending-link");
        File::options()
            .create(true)
            .append(true)
            .open(&pending)
            .map_err(err)?;
        check(cancel)?;
        if needs.rust {
            notify(Progress::Rust);
            install(
                cache,
                std::str::from_utf8(&self.compiler).map_err(err)?,
                cancel,
            )?;
        }
        check(cancel)?;
        notify(Progress::Verify);
        if !available(cache, &self.compiler, cancel) {
            return Err("A matching Rust compiler is required".into());
        }
        // Exercise the same SDK dependencies and linker as a real preview.
        // The probe has no user input and its executable is never launched.
        let stage = tempfile::tempdir_in(cache).map_err(err)?;
        fs::write(stage.path().join("entry.rs"), r#"
            fn main() {
                let style = po_ui_templates::native::GroupedStyle::with_component_type("probe", |_| Ok(()));
                puppyone_desktop::launch_with_regions(style, |r| r);
            }
        "#).map_err(err)?;
        super::native_window(cache, &kit, stage.path(), cancel).map_err(|error| {
            let hint = if cfg!(target_os = "macos") {
                "Check that Xcode Command Line Tools are installed."
            } else if cfg!(target_os = "windows") {
                "Check that MSVC Build Tools and the Windows SDK are installed."
            } else {
                "Check that a system C linker is installed."
            };
            format!("Creative SDK link check failed. {hint} {error}")
        })?;
        check(cancel)?;
        fs::remove_file(pending).map_err(err)?;
        Ok(kit)
    }

    async fn download(
        &self,
        partial: &Path,
        cancel: &AtomicBool,
        notify: &impl Fn(Progress),
    ) -> Result<Vec<PathBuf>, String> {
        let prefix = match self.channel {
            Channel::Stable => "desktop/creative-sdk",
            Channel::Internal => "desktop/internal/creative-sdk",
            Channel::Dev => return Err("Local builds require a local SDK".into()),
        };
        let mut config = updates::configuration(&build_identity::current(), |_| None);
        config.channel = self.channel;
        let base =
            url::Url::parse(&format!("https://downloads.puppyone.ai/{prefix}/")).map_err(err)?;
        let client = updates::client(&config, &base, Duration::from_secs(600))?;
        let mut files = Vec::new();
        let total = self.parts.iter().map(|p| p.1).sum();
        let mut done = 0;
        for (key, size) in &self.parts {
            check(cancel)?;
            let file = partial.join(key);
            if !verified(&file, key, *size) {
                let url = base.join(&format!("{key}.part")).map_err(err)?;
                let fetch = fetch_part(&client, url, &file, *size, key, |n| {
                    notify(Progress::Download(done + n, total))
                });
                tokio::pin!(fetch);
                loop {
                    tokio::select! {
                        result = &mut fetch => { result?; break; }
                        _ = tokio::time::sleep(Duration::from_millis(200)) => check(cancel)?,
                    }
                }
            }
            done += size;
            notify(Progress::Download(done, total));
            files.push(file);
        }
        Ok(files)
    }

    fn unpack(
        &self,
        cache: &Path,
        files: Vec<PathBuf>,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, String> {
        let dir = self.directory(cache);
        let stage = tempfile::tempdir_in(cache).map_err(err)?;
        let mut hash = Sha256::new();
        let mut input: Box<dyn Read> = Box::new(io::empty());
        for file in files {
            check(cancel)?;
            let mut file = File::open(file).map_err(err)?;
            io::copy(&mut file, &mut hash).map_err(err)?;
            io::Seek::rewind(&mut file).map_err(err)?;
            input = Box::new(input.chain(file));
        }
        if format!("{:x}", hash.finalize()) != self.digest {
            return Err("Creative SDK checksum mismatch".into());
        }
        let mut tar = tar::Archive::new(GzDecoder::new(io::BufReader::new(input)));
        let mut remaining = 5u64 * 1024 * 1024 * 1024;
        for item in tar.entries().map_err(err)? {
            check(cancel)?;
            let mut item = item.map_err(err)?;
            let name = item.path().map_err(err)?.into_owned();
            if !item.header().entry_type().is_file()
                || name.file_name() != Some(name.as_os_str())
                || name.to_string_lossy().contains(['\\', ':'])
                || item.size() > remaining
            {
                return Err("Unexpected Creative SDK archive entry".into());
            }
            remaining -= item.size();
            let mut out = File::create_new(stage.path().join(name)).map_err(err)?;
            io::copy(&mut item, &mut out).map_err(err)?;
        }
        check(cancel)?;
        if !self.valid(stage.path()) {
            return Err("Incomplete Creative SDK".into());
        }
        if self.valid(&dir) {
            return Ok(dir);
        }
        // Preserve a damaged installation until the replacement has verified.
        let old = tempfile::tempdir_in(cache).map_err(err)?;
        let backup = old.path().join("old");
        if dir.exists() {
            fs::rename(&dir, &backup).map_err(err)?;
        }
        if let Err(e) = fs::rename(stage.path(), &dir) {
            if self.valid(&dir) {
                return Ok(dir);
            }
            let _ = fs::rename(backup, &dir);
            return Err(err(e));
        }
        Ok(dir)
    }
}

fn verified(path: &Path, key: &str, size: u64) -> bool {
    if !path
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == size)
    {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash).is_ok() && format!("{:x}", hash.finalize()) == key
}

async fn fetch_part(
    client: &reqwest::Client,
    url: url::Url,
    dest: &Path,
    size: u64,
    key: &str,
    progress: impl Fn(u64),
) -> Result<(), String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(err)?
        .error_for_status()
        .map_err(err)?;
    if response.status() != reqwest::StatusCode::OK
        || response.content_length().is_some_and(|v| v != size)
    {
        return Err("Unexpected Creative SDK response".into());
    }
    let mut chunks = response.bytes_stream();
    let mut tmp = tempfile::NamedTempFile::new_in(dest.parent().unwrap()).map_err(err)?;
    let mut hash = Sha256::new();
    let mut received = 0;
    let mut report = 0;
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(err)?;
        received += chunk.len() as u64;
        if received > size {
            return Err("Oversized Creative SDK download".into());
        }
        hash.update(&chunk);
        tmp.write_all(&chunk).map_err(err)?;
        if received >= report + 1024 * 1024 {
            report = received;
            progress(received);
        }
    }
    if received != size || format!("{:x}", hash.finalize()) != key {
        return Err("Creative SDK part checksum mismatch".into());
    }
    tmp.persist(dest).map_err(err)?;
    Ok(())
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/creative_sdk.rs"]
mod integration_tests;

#[cfg(all(
    test,
    feature = "live-tests",
    target_os = "macos",
    target_arch = "aarch64"
))]
#[path = "../../../../../../tests/regression/platform/live/po_platform/creative_sdk.rs"]
mod e2e_live_tests;
