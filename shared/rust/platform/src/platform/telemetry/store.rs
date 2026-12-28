//! The four telemetry files under `<data dir>/desktop-telemetry`
//! (`electron/main/telemetry/infrastructure/*`): each is an atomic JSON
//! document that normalizes whatever it reads, so a damaged or foreign file
//! falls back to its default instead of failing the app.
use super::contract::{self, Event, Level, NOTICE_VERSION};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
};

pub const PREFERENCES: &str = "preferences-v1.json";
pub const IDENTITY: &str = "identity-v1.json";
pub const LIFECYCLE: &str = "lifecycle-v1.json";
pub const QUEUE: &str = "queue-v1.json";
/// The queue keeps at most this many events.
pub const MAX_QUEUED: usize = 32;

/// `createAtomicJsonFile`.
#[derive(Clone, Debug)]
pub struct JsonFile {
    path: PathBuf,
}
impl JsonFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
    /// The document, or `None` when it is missing or not JSON.
    pub fn read(&self) -> io::Result<Option<Value>> {
        match std::fs::read(&self.path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// Two-space JSON and a newline, written to a private temp file (0600)
    /// in a private directory (0700) and renamed into place.
    pub fn write(&self, value: &impl Serialize) -> io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        create_private_dir(dir)?;
        let mut payload = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
        payload.push(b'\n');
        let millis = chrono::Utc::now().timestamp_millis();
        let temp = PathBuf::from(format!(
            "{}.{}.{millis}.tmp",
            self.path.display(),
            std::process::id()
        ));
        let result = (|| {
            let mut file = private_file(&temp)?;
            file.write_all(&payload)?;
            file.sync_all()?;
            std::fs::rename(&temp, &self.path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temp);
        }
        result
    }
    pub fn remove(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
    pub fn exists(&self) -> bool {
        self.path.is_file()
    }
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}
fn private_file(path: &Path) -> io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// `telemetry-preference-store`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Preference {
    pub version: u32,
    pub level: Level,
    pub notice_seen_version: u32,
    pub updated_at: Option<String>,
}
impl Preference {
    /// `createDefaultTelemetryPreference`.
    pub fn default_for(level: Level) -> Self {
        Self {
            version: 1,
            level,
            notice_seen_version: 0,
            updated_at: None,
        }
    }
    /// `normalizePreference`.
    pub fn normalize(value: Option<&Value>, default_level: Level) -> Self {
        let fallback = Self::default_for(default_level);
        let Some(value) = value.filter(|v| v.get("version").and_then(Value::as_u64) == Some(1))
        else {
            return fallback;
        };
        let level = value
            .get("level")
            .and_then(|l| serde_json::from_value(l.clone()).ok())
            .unwrap_or(default_level);
        let notice_seen_version = value
            .get("notice_seen_version")
            .and_then(Value::as_u64)
            .filter(|v| *v <= u64::from(NOTICE_VERSION))
            .map_or(0, |v| v as u32);
        let updated_at = value
            .get("updated_at")
            .and_then(Value::as_str)
            .and_then(iso_instant);
        Self {
            version: 1,
            level,
            notice_seen_version,
            updated_at,
        }
    }
}

/// `new Date(value).toISOString()` for an RFC 3339 instant.
pub fn iso_instant(value: &str) -> Option<String> {
    chrono::DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|d| iso(d.with_timezone(&chrono::Utc)))
}
pub fn iso(instant: chrono::DateTime<chrono::Utc>) -> String {
    instant.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// `telemetry-lifecycle-store`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Lifecycle {
    pub version: u32,
    /// "fresh" (counted for first-run cohorts) or "baseline".
    pub cohort_status: Cohort,
    pub first_run_utc_day: Option<String>,
    pub first_run_enqueued: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cohort {
    Fresh,
    Baseline,
}
impl Lifecycle {
    /// `createInitialTelemetryLifecycle`.
    pub fn initial(fresh: bool) -> Self {
        Self {
            version: 1,
            cohort_status: if fresh {
                Cohort::Fresh
            } else {
                Cohort::Baseline
            },
            first_run_utc_day: None,
            first_run_enqueued: !fresh,
        }
    }
    /// `neutralizeTelemetryLifecycle`: a baseline that remembers no day.
    pub fn neutral() -> Self {
        Self::initial(false)
    }
    /// `normalizeLifecycle` / `requireLifecycle`.
    pub fn normalize(value: Option<&Value>) -> Option<Self> {
        let value = value?;
        if value.get("version").and_then(Value::as_u64) != Some(1) {
            return None;
        }
        let cohort: Cohort = serde_json::from_value(value.get("cohort_status")?.clone()).ok()?;
        let fresh = cohort == Cohort::Fresh;
        let enqueued = value.get("first_run_enqueued") == Some(&Value::Bool(true));
        if !fresh && !enqueued {
            return None;
        }
        let first_run_utc_day = if fresh && enqueued {
            let day = value.get("first_run_utc_day").and_then(Value::as_str)?;
            Some(contract::utc_day(day).then(|| day.to_string())?)
        } else {
            None
        };
        Some(Self {
            version: 1,
            cohort_status: cohort,
            first_run_utc_day,
            first_run_enqueued: enqueued,
        })
    }
}

/// `telemetry-queue-store`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Queue {
    pub version: u32,
    pub last_enqueued_utc_day: Option<String>,
    pub events: Vec<Event>,
}
impl Queue {
    /// `createEmptyTelemetryQueue`.
    pub fn empty() -> Self {
        Self {
            version: 1,
            last_enqueued_utc_day: None,
            events: Vec::new(),
        }
    }
    /// `normalizeQueue`: only valid events, the newest 32.
    pub fn normalize(value: Option<&Value>) -> Self {
        let Some(value) = value.filter(|v| v.get("version").and_then(Value::as_u64) == Some(1))
        else {
            return Self::empty();
        };
        let mut events: Vec<Event> = value
            .get("events")
            .and_then(Value::as_array)
            .map(|events| {
                events
                    .iter()
                    .filter(|e| contract::is_event(e))
                    .filter_map(|e| serde_json::from_value(e.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();
        keep_newest(&mut events);
        let last_enqueued_utc_day = value
            .get("last_enqueued_utc_day")
            .and_then(Value::as_str)
            .filter(|d| contract::day_shape(d))
            .map(str::to_string);
        Self {
            version: 1,
            last_enqueued_utc_day,
            events,
        }
    }
}
pub fn keep_newest(events: &mut Vec<Event>) {
    if events.len() > MAX_QUEUED {
        events.drain(..events.len() - MAX_QUEUED);
    }
}

/// `telemetry-identity-store`: a random local secret from which the monthly
/// activity ID and the cohort retention ID are derived (HMAC-SHA256), so
/// neither can be linked to the other or across months without it.
pub struct IdentityStore {
    file: JsonFile,
    secret: Option<String>,
    random: Box<dyn Fn() -> [u8; 32] + Send + Sync>,
}
impl IdentityStore {
    pub fn new(path: PathBuf, random: Box<dyn Fn() -> [u8; 32] + Send + Sync>) -> Self {
        Self {
            file: JsonFile::new(path),
            secret: None,
            random,
        }
    }
    fn stored(&mut self) -> io::Result<Option<String>> {
        if let Some(secret) = &self.secret {
            return Ok(Some(secret.clone()));
        }
        let value = self.file.read()?;
        let secret = value
            .filter(|v| v.get("version").and_then(Value::as_u64) == Some(1))
            .and_then(|v| v.get("secret").and_then(Value::as_str).map(str::to_string))
            .filter(|s| {
                s.len() == 43
                    && s.bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            });
        self.secret.clone_from(&secret);
        Ok(secret)
    }
    pub fn has_stored_identity(&mut self) -> io::Result<bool> {
        Ok(self.stored()?.is_some())
    }
    fn secret(&mut self) -> io::Result<String> {
        if let Some(secret) = self.stored()? {
            return Ok(secret);
        }
        let secret = URL_SAFE_NO_PAD.encode((self.random)());
        self.file
            .write(&serde_json::json!({"version": 1, "secret": secret}))?;
        self.secret = Some(secret.clone());
        Ok(secret)
    }
    fn derive(&mut self, prefix: &str, scope: &str) -> io::Result<String> {
        let secret = self.secret()?;
        let key = URL_SAFE_NO_PAD
            .decode(secret.as_bytes())
            .map_err(io::Error::other)?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&key).map_err(io::Error::other)?;
        mac.update(scope.as_bytes());
        Ok(format!(
            "{prefix}_{}",
            URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
        ))
    }
    /// Stable within a calendar month (UTC), unlinkable across months.
    pub fn monthly_anonymous_id(
        &mut self,
        now: chrono::DateTime<chrono::Utc>,
    ) -> io::Result<String> {
        let period = now.format("%Y-%m").to_string();
        self.derive("m1", &format!("puppyone-desktop-telemetry:{period}"))
    }
    pub fn retention_anonymous_id(&mut self) -> io::Result<String> {
        self.derive("r1", "puppyone-desktop-retention:v1")
    }
    pub fn clear(&mut self) -> io::Result<()> {
        self.secret = None;
        self.file.remove()
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/integration/po_platform/telemetry/store.rs"]
mod integration_tests;
