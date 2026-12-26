//! This computer's device identity per account (`device-identity.mjs`): an
//! Ed25519 key whose public half the Cloud registers, which signs this
//! computer's device connection and is its SSH host key. The private key is
//! kept in the system keychain; the file beside it holds only public IDs and
//! the public key. A lost registration reply retries with the same key; an
//! identity is never reused across accounts or deployments.
use super::ssh::new_key;
use base64::{Engine, engine::general_purpose::STANDARD};
use russh::keys::{
    PrivateKey,
    signature::Signer as _,
    ssh_key::private::{Ed25519Keypair, KeypairData},
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
use zeroize::Zeroize;

/// Where device keys are kept; nothing else ever holds a private key.
pub trait KeyStore: Send + Sync {
    fn put(&self, item: &str, secret: &[u8]) -> Result<(), String>;
    fn get(&self, item: &str) -> Result<Option<Vec<u8>>, String>;
    fn delete(&self, item: &str) -> Result<(), String>;
}
/// System credential store under [`crate::platform::credentials::Namespace::ServerDeviceKey`].
pub struct Keychain;
impl KeyStore for Keychain {
    fn put(&self, item: &str, secret: &[u8]) -> Result<(), String> {
        crate::platform::credentials::system()
            .set(
                crate::platform::credentials::Namespace::ServerDeviceKey,
                item,
                secret,
            )
            .map_err(|e| e.to_string())
    }
    fn get(&self, item: &str) -> Result<Option<Vec<u8>>, String> {
        crate::platform::credentials::system()
            .get(crate::platform::credentials::Namespace::ServerDeviceKey, item)
            .map_err(|e| e.to_string())
    }
    fn delete(&self, item: &str) -> Result<(), String> {
        crate::platform::credentials::system()
            .delete(crate::platform::credentials::Namespace::ServerDeviceKey, item)
            .map_err(|e| e.to_string())
    }
}
/// Keys in memory, for tests.
#[derive(Default)]
pub struct MemoryKeys(Mutex<std::collections::HashMap<String, Vec<u8>>>);
impl KeyStore for MemoryKeys {
    fn put(&self, item: &str, secret: &[u8]) -> Result<(), String> {
        self.0.lock().unwrap().insert(item.into(), secret.to_vec());
        Ok(())
    }
    fn get(&self, item: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.lock().unwrap().get(item).cloned())
    }
    fn delete(&self, item: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(item);
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    deployment: String,
    account_id: String,
    /// Raw Ed25519 public key, base64.
    public_key: String,
    /// The keychain item holding its seed.
    key_item: String,
    // Legacy wire address of the grant. Kept across key rotation only.
    device_id: Option<String>,
    /// The profile bound to this registration, once acknowledged by Cloud.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bound_profile: Option<uuid::Uuid>,
    /// A deleted credential is not a fresh installation. Both the caller
    /// and the Host must wait for an explicit share before replacing it.
    #[serde(default)]
    removed: bool,
    /// Rejoining restores connectivity only. A new grant requires a local choice.
    #[serde(default)]
    rejoined: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<(String, String)>,
    // Only public metadata. A retry after a crash must use the very same
    // successor, even if the Cloud committed before we received a reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<Successor>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Successor {
    public_key: String,
    key_item: String,
}
/// Grant-scoped wire credential. The historical deviceId field is the
/// registration address for IPC, SSH and access control only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub account_id: String,
    pub device_id: String,
}
/// The account of a key kept while a one-time enrollment is under way.
const ENROLLING: &str = "enrolling";
fn uuid(value: &str) -> bool {
    uuid::Uuid::parse_str(value).is_ok() && value.len() == 36
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Recovery {
    pub account: String,
    pub previous: Option<Owner>,
}

pub struct DeviceIdentity {
    file: PathBuf,
    previous: Option<PathBuf>,
    keys: Box<dyn KeyStore>,
    deployment: String,
    serial: Mutex<()>,
}
impl DeviceIdentity {
    pub fn new(file: PathBuf, keys: Box<dyn KeyStore>, deployment: &str) -> Self {
        Self {
            file,
            previous: None,
            keys,
            deployment: deployment.trim_end_matches('/').to_owned(),
            serial: Mutex::new(()),
        }
    }
    /// Discovery and caller proofs must use the same personal identity.
    /// Explicit roots, headless enrollments and disposable profiles stay isolated.
    pub(super) fn personal(dir: &Path, keys: Box<dyn KeyStore>, deployment: &str) -> Self {
        let file = "host-device-identity.json";
        let mut identity = Self::new(dir.join(file), keys, deployment);
        identity.previous = dir
            .parent()
            .filter(|root| super::process::state_dir(root) == dir)
            .and_then(crate::platform::paths::previous_host_profile)
            .map(|root| super::process::state_dir(&root).join(file));
        identity
    }

    /// A previous registration is evidence only for excluding a loopback.
    /// It must never supply a route, an active credential or a folder grant.
    pub(super) fn previous_registration(&self, current: &Owner) -> Option<Owner> {
        let old = self.previous_owner(&current.account_id)?;
        if old.0 == *current || self.key(current).ok()?.public_key() == old.1.public_key() {
            return None;
        }
        Some(old.0)
    }

    fn previous_owner(&self, account: &str) -> Option<(Owner, PrivateKey)> {
        let records = Self::records(self.previous.as_ref()?).ok()?;
        let mut matches = records
            .iter()
            .filter(|r| r.deployment == self.deployment && r.account_id == account);
        let old = matches.next()?;
        let device = old.device_id.as_deref()?;
        if matches.next().is_some()
            || old.removed
            || old.pending.is_some()
            || !uuid(device)
            || !old
                .key_item
                .starts_with(&format!("{}|{}|", self.deployment, account))
        {
            return None;
        }
        let key = self.read_key(&old.key_item, &old.public_key).ok()?;
        Some((
            Owner {
                account_id: account.to_owned(),
                device_id: device.to_ascii_lowercase(),
            },
            key,
        ))
    }

    pub(super) fn allow_initial_home(&self, owner: &Owner) -> bool {
        self.load().is_ok_and(|records| {
            records.iter().any(|r| {
                r.deployment == self.deployment
                    && r.account_id == owner.account_id
                    && r.device_id.as_ref() == Some(&owner.device_id)
                    && !r.removed
                    && !r.rejoined
            })
        })
    }

    /// None means normal operation. A tombstone requires explicit consent,
    /// even if no older, still usable device can be found.
    pub(super) fn recovery(&self, account: &str) -> Result<Option<Recovery>, String> {
        let mine = |r: &Record| r.deployment == self.deployment && r.account_id == account;
        let records = self.load()?;
        if let Some(r) = records.iter().find(|r| mine(r)) {
            if !r.removed && !(r.rejoined && r.device_id.is_none()) {
                return Ok(None);
            }
        } else if self
            .previous
            .as_ref()
            .map(|file| Self::records(file))
            .transpose()?
            .is_none_or(|rows| !rows.iter().any(mine))
        {
            return Ok(None);
        }
        Ok(Some(Recovery {
            account: account.to_owned(),
            previous: self.previous_owner(account).map(|(owner, _)| owner),
        }))
    }

    pub(super) fn retired(&self, account: &str) -> bool {
        self.load().is_ok_and(|rows| {
            rows.iter()
                .any(|r| r.deployment == self.deployment && r.account_id == account && r.removed)
        })
    }

    /// Switch a whole single-owner profile only. Never transplant a private
    /// key, grant, path or chat, or swap out another user's Host.
    pub(super) fn recover_previous(
        &self,
        owner: &Owner,
        machine: uuid::Uuid,
    ) -> Result<(), String> {
        let failure = "Unable to recover this registration.";
        let _serial = self.serial.lock().unwrap();
        let _lock = self.writer()?;
        let root = self.file.parent().and_then(Path::parent).ok_or(failure)?;
        let path = self.previous.as_ref().ok_or(failure)?;
        if self.load()?.iter().any(|r| {
            !r.removed || r.deployment != self.deployment || r.account_id != owner.account_id
        }) || Self::records(path)?.len() != 1
            || self
                .previous_owner(&owner.account_id)
                .as_ref()
                .map(|v| &v.0)
                != Some(owner)
        {
            return Err(failure.into());
        }
        crate::platform::paths::select_previous_host(root, machine).map_err(|_| failure.into())
    }

    /// App and Host are different processes. Lock a stable sibling because
    /// the identity file itself is atomically replaced on each update.
    fn writer(&self) -> Result<std::fs::File, String> {
        if let Some(dir) = self.file.parent() {
            crate::platform::fs::create_private_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.file.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        Ok(lock)
    }
    fn load(&self) -> Result<Vec<Record>, String> {
        Self::records(&self.file)
    }
    fn records(file: &Path) -> Result<Vec<Record>, String> {
        match std::fs::read(file) {
            Ok(bytes) => {
                let records: Vec<Record> =
                    serde_json::from_slice(&bytes).map_err(|_| "Invalid device identities.")?;
                if records.len() > 32 {
                    return Err("Invalid device identities.".into());
                }
                Ok(records)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    }
    fn save(&self, records: &[Record]) -> Result<(), String> {
        save_private(
            &self.file,
            &serde_json::to_vec(records).map_err(|e| e.to_string())?,
        )
    }
    /// This account's registered identity here (nobody needs to be signed in).
    pub fn existing_for(&self, account: &str) -> Option<Owner> {
        if !uuid(account) {
            return None;
        }
        self.load().ok()?.into_iter().find_map(|r| {
            (!r.removed && r.deployment == self.deployment && r.account_id == account)
                .then_some(r.device_id)
                .flatten()
                .filter(|d| uuid(d))
                .map(|device_id| Owner {
                    account_id: account.to_owned(),
                    device_id,
                })
        })
    }
    /// Registers this computer for `account` with `register(public_key)`
    /// (`POST /hosts/devices`), which answers the device id. The same key is
    /// sent again after a lost reply; the Cloud answers the same id.
    pub fn register(
        &self,
        account: &str,
        register: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Owner, String> {
        self.register_for(account, true, register)
    }

    pub(super) fn register_for(
        &self,
        account: &str,
        explicit: bool,
        register: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Owner, String> {
        self.register_named(account, explicit, None, None, |key, _| register(key))
    }

    /// Only used with the Client's own file. Reuse atomic key storage, not the
    /// Host profile, registration, continuity key or device publication API.
    pub(super) fn register_client(
        &self,
        account: &str,
        name: &str,
        platform: &str,
        register: impl FnOnce(serde_json::Value) -> Result<String, String>,
    ) -> Result<Owner, String> {
        self.register_for(account, false, |public| {
            // register_for persists the pending key before this callback and holds the writer lock.
            let pending = self.load()?.into_iter().find(|r| {
                r.deployment == self.deployment && r.account_id == account && r.public_key == public
                    && r.device_id.is_none() && !r.removed
            }).ok_or("Missing pending client credential.")?;
            let key = self.read_key(&pending.key_item, public)?;
            let timestamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| "Check this device's clock.")?.as_secs();
            let message = format!("puppyone-client-v1\n{account}\n{public}\n{platform}\n{timestamp}\n{name}");
            register(serde_json::json!({
                "public_key": public, "name": name, "platform": platform,
                "timestamp": timestamp, "signature": Self::signature(&key, &message)?,
            }))
        })
    }

    pub(super) fn register_named(
        &self,
        account: &str,
        explicit: bool,
        label: Option<(String, String)>,
        profile: Option<uuid::Uuid>,
        register: impl FnOnce(&str, Option<serde_json::Value>) -> Result<String, String>,
    ) -> Result<Owner, String> {
        let _serial = self.serial.lock().unwrap();
        if !uuid(account) {
            return Err("Sign in before registering a device.".into());
        }
        let _writer = self.writer()?;
        let mut records = self.load()?;
        let mine = |r: &Record| r.deployment == self.deployment && r.account_id == account;
        // Two populated profiles can contain different accounts. An absent
        // current record must not silently replace an older grant or tombstone.
        let has_previous = !records.iter().any(mine)
            && self
                .previous
                .as_ref()
                .map(|path| Self::records(path))
                .transpose()?
                .is_some_and(|rows| rows.iter().any(mine));
        if !explicit
            && records
                .iter()
                .any(|r| mine(r) && r.rejoined && r.device_id.is_none())
        {
            return Err("Reconnect this computer first.".into());
        }
        if !explicit && has_previous {
            return Err(
                "Previous Host registration found. Confirm sharing on this computer.".into(),
            );
        }
        let rejoined = has_previous || records.iter().any(|r| mine(r) && r.removed);
        if rejoined {
            if !explicit {
                return Err(
                    "This computer was removed. Share a folder here to add it again.".into(),
                );
            }
            records.retain(|r| !mine(r));
        }
        let index = match records.iter().position(mine) {
            Some(index) => index,
            None => {
                let key = new_key();
                let KeypairData::Ed25519(pair) = key.key_data() else {
                    return Err("Unsupported device key.".into());
                };
                let item = format!("{}|{account}|{}", self.deployment, uuid::Uuid::new_v4());
                let mut seed = STANDARD.encode(pair.private.to_bytes());
                let stored = self.keys.put(&item, seed.as_bytes());
                seed.zeroize();
                stored.map_err(|_| "Device key storage is unavailable.")?;
                records.push(Record {
                    deployment: self.deployment.clone(),
                    account_id: account.to_owned(),
                    public_key: STANDARD.encode(pair.public.0),
                    key_item: item,
                    device_id: None,
                    bound_profile: None,
                    removed: false,
                    rejoined,
                    label: None,
                    pending: None,
                });
                self.save(&records)?;
                records.len() - 1
            }
        };
        let existing = records[index].device_id.clone().filter(|d| uuid(d));
        if let (Some(bound), Some(current)) = (records[index].bound_profile, profile)
            && bound != current
        {
            return Err("This registration belongs to another Host profile.".into());
        }
        if let Some(device) = existing.clone()
            && (profile.is_none()
                || records[index].bound_profile == profile
                || records[index].pending.is_some())
        {
            return Ok(Owner {
                account_id: account.to_owned(),
                device_id: device,
            });
        }
        let proof = match (profile, label.as_ref()) {
            (Some(id), Some((name, platform))) => {
                Some(self.identity_proof(&records[index], id, name, platform)?)
            }
            (None, _) => None,
            _ => return Err("Missing Host registration details.".into()),
        };
        let device = register(&records[index].public_key, proof)?;
        if existing
            .as_ref()
            .is_some_and(|old| !old.eq_ignore_ascii_case(&device))
        {
            return Err("Registration changed during identity binding.".into());
        }
        if !uuid(&device) {
            return Err("Device registration returned an invalid ID.".into());
        }
        records[index].device_id = Some(device.to_lowercase());
        records[index].bound_profile = profile;
        if existing.is_none() {
            records[index].label = label;
        }
        self.save(&records)?;
        Ok(Owner {
            account_id: account.to_owned(),
            device_id: device.to_lowercase(),
        })
    }
    /// The device this computer enrolled as on this Cloud, if it did (a cloud
    /// computer has one owner).
    pub fn enrolled(&self) -> Option<Owner> {
        self.load().ok()?.into_iter().find_map(|r| {
            let device = r.device_id.filter(|d| uuid(d))?;
            (r.deployment == self.deployment && uuid(&r.account_id)).then_some(Owner {
                account_id: r.account_id,
                device_id: device,
            })
        })
    }

    /// Enrolls this computer with a one-time code (a cloud computer, where
    /// no one signs in): `enroll(public_key)` is the Cloud's
    /// `POST /hosts/devices/enroll` and answers the owner's account and the
    /// device. The key is kept before asking, so a lost reply proves the
    /// same key again.
    pub fn enroll(
        &self,
        enroll: impl FnOnce(&str) -> Result<(String, String), String>,
    ) -> Result<Owner, String> {
        if let Some(owner) = self.enrolled() {
            return Ok(owner);
        }
        let _serial = self.serial.lock().unwrap();
        let _writer = self.writer()?;
        if let Some(owner) = self.enrolled() {
            return Ok(owner);
        }
        let mut records = self.load()?;
        let index = match records
            .iter()
            .position(|r| r.deployment == self.deployment && r.account_id == ENROLLING)
        {
            Some(index) => index,
            None => {
                let key = new_key();
                let KeypairData::Ed25519(pair) = key.key_data() else {
                    return Err("Unsupported device key.".into());
                };
                let item = format!("{}|{ENROLLING}|{}", self.deployment, uuid::Uuid::new_v4());
                let mut seed = STANDARD.encode(pair.private.to_bytes());
                let stored = self.keys.put(&item, seed.as_bytes());
                seed.zeroize();
                stored.map_err(|_| "Device key storage is unavailable.")?;
                records.push(Record {
                    deployment: self.deployment.clone(),
                    account_id: ENROLLING.to_owned(),
                    public_key: STANDARD.encode(pair.public.0),
                    key_item: item,
                    device_id: None,
                    bound_profile: None,
                    removed: false,
                    rejoined: false,
                    label: None,
                    pending: None,
                });
                self.save(&records)?;
                records.len() - 1
            }
        };
        let (account, device) = enroll(&records[index].public_key)?;
        if !uuid(&account) || !uuid(&device) {
            return Err("Enrollment returned an invalid identity.".into());
        }
        records[index].account_id = account.to_lowercase();
        records[index].device_id = Some(device.to_lowercase());
        self.save(&records)?;
        Ok(Owner {
            account_id: account.to_lowercase(),
            device_id: device.to_lowercase(),
        })
    }

    /// After a definite revocation: the key goes, so a later share registers
    /// a new device.
    pub fn forget(&self, owner: &Owner) -> bool {
        let _serial = self.serial.lock().unwrap();
        let Ok(_writer) = self.writer() else { return false };
        let Ok(mut records) = self.load() else { return false };
        let Some(record) = records.iter_mut().find(|r| {
            r.deployment == self.deployment && r.account_id == owner.account_id
                && r.device_id.as_deref() == Some(owner.device_id.as_str())
        }) else { return false };
        let item = std::mem::take(&mut record.key_item);
        let pending = record.pending.take();
        record.public_key.clear();
        record.device_id = None;
        record.removed = true;
        let saved = self.save(&records).is_ok();
        if let Some(next) = pending {
            let _ = self.keys.delete(&next.key_item);
        }
        let _ = self.keys.delete(&item);
        saved
    }
    /// The device key of a registered identity, in memory only.
    pub fn key(&self, owner: &Owner) -> Result<PrivateKey, String> {
        let record = self
            .load()?
            .into_iter()
            .find(|r| {
                r.deployment == self.deployment
                    && r.account_id == owner.account_id
                    && r.device_id.as_deref() == Some(owner.device_id.as_str())
            })
            .ok_or("This device is not registered.")?;
        self.read_key(&record.key_item, &record.public_key)
    }

    fn stored_pair(&self, item: &str) -> Result<Option<Ed25519Keypair>, String> {
        let Some(mut stored) = self.keys.get(item)? else {
            return Ok(None);
        };
        let seed = STANDARD.decode(&stored).map_err(|_| "Invalid device key.");
        stored.zeroize();
        let mut seed = seed?;
        let pair = seed.as_slice().try_into().map(Ed25519Keypair::from_seed);
        seed.zeroize();
        Ok(Some(pair.map_err(|_| "Invalid device key.")?))
    }

    fn read_key(&self, item: &str, public: &str) -> Result<PrivateKey, String> {
        let pair = self
            .stored_pair(item)?
            .ok_or("This device's key is missing.")?;
        if STANDARD.encode(pair.public.0) != public {
            return Err("This device's key does not match its registration.".into());
        }
        Ok(PrivateKey::from(pair))
    }

    /// Serialized by the identity writer. This key only proves continuity
    /// across grants. It cannot authenticate a connection or grant a folder.
    fn identity_proof(
        &self,
        record: &Record,
        profile: uuid::Uuid,
        name: &str,
        platform: &str,
    ) -> Result<serde_json::Value, String> {
        let account = &record.account_id;
        let item = format!("{}|{account}|profile|{profile}", self.deployment);
        let continuity = match self.stored_pair(&item)? {
            Some(pair) => PrivateKey::from(pair),
            None => {
                let key = new_key();
                let KeypairData::Ed25519(pair) = key.key_data() else {
                    return Err("Invalid key.".into());
                };
                let mut seed = STANDARD.encode(pair.private.to_bytes());
                let stored = self.keys.put(&item, seed.as_bytes());
                seed.zeroize();
                stored?;
                key
            }
        };
        let KeypairData::Ed25519(pair) = continuity.key_data() else {
            return Err("Invalid key.".into());
        };
        let identity_key = STANDARD.encode(pair.public.0);
        let current = self.read_key(&record.key_item, &record.public_key)?;
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "Check this computer's clock.")?
            .as_secs();
        let message = format!(
            "puppyone-device-id-v1\n{account}\n{profile}\n{}\n{identity_key}\n{platform}\n{timestamp}\n{name}",
            record.public_key
        );
        Ok(serde_json::json!({
            "device_id": profile, "identity_key":identity_key, "timestamp": timestamp,
            "signature": Self::signature(&current, &message)?,
            "identity_signature":Self::signature(&continuity, &message)?,
        }))
    }
    /// `signForDevice`: the device key's raw Ed25519 signature, base64.
    pub fn sign(&self, owner: &Owner, payload: &str) -> Result<String, String> {
        Self::signature(&self.key(owner)?, payload)
    }

    fn signature(key: &PrivateKey, payload: &str) -> Result<String, String> {
        let KeypairData::Ed25519(pair) = key.key_data() else {
            return Err("Unsupported device key.".into());
        };
        let signature: russh::keys::ssh_key::Signature = pair
            .try_sign(payload.as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(STANDARD.encode(signature.as_bytes()))
    }
    /// Re-pair without replacing the Machine. Never issue a new registration
    /// on a missing signing key or an unverified acknowledgement.
    pub(super) fn refresh(
        &self,
        owner: &Owner,
        name: &str,
        platform: &str,
        rotate: bool,
        request: impl FnOnce(serde_json::Value) -> Result<String, String>,
    ) -> Result<bool, String> {
        let _serial = self.serial.lock().unwrap();
        let _writer = self.writer()?;
        let mut records = self.load()?;
        let i = records
            .iter()
            .position(|r| {
                !r.removed
                    && r.deployment == self.deployment
                    && r.account_id == owner.account_id
                    && r.device_id.as_ref() == Some(&owner.device_id)
            })
            .ok_or("This computer is no longer registered.")?;
        let label = Some((name.to_owned(), platform.to_owned()));
        if !rotate && records[i].pending.is_none() && records[i].label == label {
            return Ok(false);
        }
        let current = self.key(owner)?;
        if rotate && records[i].pending.is_none() {
            let next = new_key();
            let KeypairData::Ed25519(pair) = next.key_data() else {
                return Err("Unsupported device key.".into());
            };
            let item = format!(
                "{}|{}|{}",
                self.deployment,
                owner.account_id,
                uuid::Uuid::new_v4()
            );
            let mut seed = STANDARD.encode(pair.private.to_bytes());
            let stored = self.keys.put(&item, seed.as_bytes());
            seed.zeroize();
            stored?;
            records[i].pending = Some(Successor {
                public_key: STANDARD.encode(pair.public.0),
                key_item: item.clone(),
            });
            if let Err(error) = self.save(&records) {
                let _ = self.keys.delete(&item);
                return Err(error);
            }
        }
        let record = &records[i];
        let (public, next) = match &record.pending {
            Some(next) => (
                &next.public_key,
                self.read_key(&next.key_item, &next.public_key)?,
            ),
            None => (&record.public_key, current.clone()),
        };
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "Check this computer's clock.")?
            .as_secs();
        let payload = format!(
            "puppyone-machine-v1\n{}\n{}\n{}\n{public}\n{platform}\n{timestamp}\n{name}",
            owner.account_id, owner.device_id, record.public_key
        );
        let response = request(serde_json::json!({
            "public_key": public, "name": name, "platform": platform,
            "refresh": {"device_id": owner.device_id, "previous_key":record.public_key,
                "timestamp":timestamp, "signature":Self::signature(&current, &payload)?,
                "successor_signature":Self::signature(&next, &payload)?}
        }));
        if response.is_err() && record.pending.is_none() {
            return Ok(false);
        }
        let id = response?;
        if !owner.device_id.eq_ignore_ascii_case(&id) {
            return Err("Machine identity changed during registration.".into());
        }
        let old = records[i].pending.take().map(|next| {
            records[i].public_key = next.public_key;
            std::mem::replace(&mut records[i].key_item, next.key_item)
        });
        records[i].label = label;
        self.save(&records)?;
        if let Some(item) = &old {
            let _ = self.keys.delete(item);
        }
        Ok(old.is_some())
    }

    /// Signs HTTP/WebSocket caller-identity headers proving this computer is an
    /// active, non-revoked device of `owner.account_id`. Matches the backend
    /// `connection_auth.caller_request_message` format verbatim.
    pub fn caller_proof_headers(
        &self,
        owner: &Owner,
        scope: &str,
        target: &str,
    ) -> Result<Vec<(String, String)>, String> {
        self.proof_headers(owner, &owner.device_id, scope, target)
    }

    pub(super) fn client_proof_headers(
        &self, owner: &Owner, scope: &str, target: &str,
    ) -> Result<Vec<(String, String)>, String> {
        self.proof_headers(owner, &format!("{CLIENT_PREFIX}{}", owner.device_id), scope, target)
    }

    fn proof_headers(
        &self, owner: &Owner, address: &str, scope: &str, target: &str,
    ) -> Result<Vec<(String, String)>, String> {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let payload = caller_request_payload(&owner.account_id, address, scope, target, timestamp);
        let signature = self.sign(owner, &payload)?;
        Ok(vec![
            (CALLER_DEVICE_HEADER.to_owned(), address.to_owned()),
            (CALLER_TIMESTAMP_HEADER.to_owned(), timestamp.to_string()),
            (CALLER_SIGNATURE_HEADER.to_owned(), signature),
        ])
    }
}

pub(super) const CLIENT_PREFIX: &str = "client:";
pub const CALLER_DEVICE_HEADER: &str = "X-PuppyOne-Device-Id";
pub const CALLER_TIMESTAMP_HEADER: &str = "X-PuppyOne-Device-Timestamp";
pub const CALLER_SIGNATURE_HEADER: &str = "X-PuppyOne-Device-Signature";

pub fn caller_request_payload(
    owner: &str,
    caller_device: &str,
    scope: &str,
    target: &str,
    timestamp: u64,
) -> String {
    format!("puppyone-host-caller-v1\n{owner}\n{caller_device}\n{scope}\n{target}\n{timestamp}")
}

/// Written whole, for this user only.
pub(super) fn save_private(file: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let temp = file.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let written = (|| {
        let mut out = crate::platform::fs::open_private_create_new(&temp)?;
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&temp, file)
    })();
    let _ = std::fs::remove_file(&temp);
    written.map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "../../../../../tests/regression/hosts/integration/po_workspace/hosts/identity.rs"]
mod integration_tests;
