//! A push destination belongs to an installation, not a login. Persist the
//! Ed25519 seed in Keychain/Keystore and sign each intent with its account.
//! A previous login's delayed request must never overwrite a newer revision.
use crate::Mobile;
use ed25519_dalek::{Signer, SigningKey};
use po_platform::platform::credentials::{self, Namespace};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Intent {
    platform: String,
    token: String,
    approvals: bool,
    finished: bool,
    activity: String,
    session: String,
    computer: String,
}

impl Intent {
    fn signed(&self, key: &SigningKey, owner: &str, revision: u64, device: &str) -> Value {
        let digest = hex::encode(Sha256::digest(self.token.as_bytes()));
        let message = format!(
            "puppyone-mobile-push-v1\n{owner}\n{}\n{digest}\n{revision}\n{}\n{}\n{}\n{device}\n{}",
            self.platform,
            u8::from(self.approvals),
            u8::from(self.finished),
            self.activity,
            self.session,
        );
        let mut body = json!({
            "installation": hex::encode(key.verifying_key().to_bytes()),
            "signature": hex::encode(key.sign(message.as_bytes()).to_bytes()),
            "revision": revision, "token": self.token, "platform": self.platform,
            "approvals": self.approvals, "finished": self.finished,
        });
        if !self.activity.is_empty() {
            body["activity"] = json!(self.activity);
            body["device_id"] = json!(device);
            body["session_id"] = json!(self.session);
        }
        body
    }
}

// Reserve order before scheduling blocking work. An older foreground refresh
// that only reaches the Keychain after logout must not get a newer revision.
static LAST_APP_INTENT: AtomicU64 = AtomicU64::new(0);

fn identity(api: &str, app_order: Option<u64>) -> Option<(SigningKey, u64)> {
    // Serialize the read/advance/write even when ActivityKit and the application
    // token arrive together. No fallback to a new identity on a storage error.
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().ok()?;
    if app_order.is_some_and(|order| order != LAST_APP_INTENT.load(Ordering::Acquire)) {
        return None;
    }
    let store = credentials::system();
    let name = format!(
        "mobile-push-v1-{}",
        hex::encode(Sha256::digest(api.as_bytes()))
    );
    let ns = Namespace::CloudSignIn;
    let mut saved = [0u8; 40];
    match store.get(ns, &name).ok()? {
        Some(data) => saved = data.try_into().ok()?,
        None => getrandom::fill(&mut saved[..32]).ok()?,
    }
    let previous = u64::from_be_bytes(saved[32..].try_into().ok()?);
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_micros() as u64;
    let revision = micros.max(previous.checked_add(1)?);
    saved[32..].copy_from_slice(&revision.to_be_bytes());
    store.set(ns, &name, &saved).ok()?;
    Some((
        SigningKey::from_bytes(saved[..32].try_into().ok()?),
        revision,
    ))
}

impl Mobile {
    async fn submit_push(&self, intent: Intent) -> bool {
        if intent.token.is_empty()
            || !matches!(intent.platform.as_str(), "apns" | "apns-sandbox" | "fcm")
        {
            return false;
        }
        let broker = self.shared.broker.clone();
        let Some(binding) = broker.signed_in_binding() else {
            return false;
        };
        let Some(access) = self.shared.agents.current_access(None) else {
            return false;
        };
        let app_order = intent
            .activity
            .is_empty()
            .then(|| LAST_APP_INTENT.fetch_add(1, Ordering::AcqRel) + 1);
        let duration = if intent.approvals || intent.finished {
            10_000
        } else {
            1_500
        };
        crate::runtime::get()
            .spawn(async move {
                let task = tokio::task::spawn_blocking(move || {
                    let (key, revision) = identity(binding.environment.api(), app_order)?;
                    if broker.signed_in_binding().as_ref() != Some(&binding) {
                        return None;
                    }
                    let device = if intent.activity.is_empty() {
                        String::new()
                    } else {
                        access
                            .client
                            .status(&intent.computer)
                            .ok()??
                            .server_device_id?
                            .to_lowercase()
                    };
                    let body = intent.signed(&key, &binding.user, revision, &device);
                    access.client.mobile_push(body).ok()
                });
                matches!(
                    tokio::time::timeout(Duration::from_millis(duration), task).await,
                    Ok(Ok(Some(())))
                )
            })
            .await
            .unwrap_or(false)
    }
}

#[uniffi::export]
impl Mobile {
    pub async fn update_push(
        &self,
        platform: String,
        token: String,
        approvals: bool,
        finished: bool,
    ) -> bool {
        self.submit_push(Intent {
            platform,
            token,
            approvals,
            finished,
            activity: String::new(),
            session: String::new(),
            computer: String::new(),
        })
        .await
    }

    /// Activity tokens are never app tokens. Resolve the Server without opening
    /// compute; the server also verifies the account owns this exact session.
    pub async fn update_activity(
        &self,
        platform: String,
        token: String,
        activity: String,
        computer: String,
        session: String,
        enabled: bool,
    ) -> bool {
        if activity.is_empty() || computer.is_empty() || session.is_empty() || platform == "fcm" {
            return false;
        }
        self.submit_push(Intent {
            platform,
            token,
            approvals: enabled,
            finished: enabled,
            activity,
            session,
            computer,
        })
        .await
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/workbench/unit/po_mobile/push.rs"]
mod unit_tests;
