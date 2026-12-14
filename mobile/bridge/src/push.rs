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
        let Some(access) = self.shared.agents.current_access() else {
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
                            .host_device_id?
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

    /// Activity tokens are never app tokens. Resolve the Host without opening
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
mod tests {
    use super::*;

    #[test]
    fn signature_covers_identity_preferences_and_session() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let mut intent = Intent {
            platform: "apns".into(),
            token: "ab".repeat(32),
            approvals: true,
            finished: false,
            activity: String::new(),
            session: String::new(),
            computer: String::new(),
        };
        let owner = "11111111-1111-1111-1111-111111111111";
        let signed = intent.signed(&key, owner, 123, "");
        // Same vector as Cloud's test_rust_registration_vector.
        assert_eq!(
            signed["signature"],
            concat!(
                "1f05c098600c3ccb180b2c54fa952ea6b4baaee02e74abd499794a82bb9b8aa2",
                "79a8e51f78f24ad09bbeb366327f6f7cd8ec90468061f99d38d4e518a34d650d"
            )
        );
        assert!(signed.get("session_id").is_none());
        assert_ne!(
            signed["signature"],
            intent.signed(&key, "other", 123, "")["signature"]
        );
        intent.finished = true;
        assert_ne!(
            signed["signature"],
            intent.signed(&key, owner, 123, "")["signature"]
        );
        intent.activity = "live".into();
        intent.session = "s1".into();
        let live = intent.signed(&key, owner, 124, "device");
        assert_eq!(live["session_id"], "s1");
        assert_ne!(
            live["signature"],
            intent.signed(&key, owner, 124, "other")["signature"]
        );
    }
}
