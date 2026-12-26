//! A new cloud computer's Server enrolls itself (ADR-025 decision A).
//!
//! No one signs in on a cloud computer. When the Cloud creates one it writes
//! a one-time code to the Host's enrollment file; the Server proves it once
//! (`POST /hosts/devices/enroll`) with its own public key, becomes a device
//! of the computer's owner sharing its workspace for the owner's Agents, and
//! connects. Until a code arrives the Server serves this computer as usual and
//! looks again every few seconds; a code the Cloud refuses (spent, expired)
//! is dropped, and the Cloud hands a fresh one the next time the computer is
//! ready. No person's credential is ever sent.
use crate::config::{Enrollment, SHARED_FOLDER_NAME};
use po_workspace::workspace::hosts::remote::runtime;
use po_workspace::workspace::hosts::service::{Enrolled, ServerService};
use serde_json::json;
use std::sync::{Arc, Weak};
use std::time::Duration;

/// How often a Server without its device looks for its code.
#[cfg(not(any(test, feature = "test-support")))]
const LOOK_AGAIN: Duration = Duration::from_secs(5);
#[cfg(any(test, feature = "test-support"))]
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// Why one try did not enroll.
#[derive(Debug, PartialEq, Eq)]
enum Missed {
    /// The Cloud refused the code: it will not work again.
    Refused,
    /// Anything else (no Cloud yet, the network): try again.
    Later(String),
}

/// Enrolls `host` once its code arrives, on a thread of its own; stops once
/// it is a device, or when the Server goes away.
pub fn watch(host: &Arc<ServerService>, api: String, enrollment: Enrollment) {
    let host = Arc::downgrade(host);
    std::thread::Builder::new()
        .name("puppyone-host-enrollment".into())
        .spawn(move || run(host, &api, &enrollment))
        .ok();
}

fn run(host: Weak<ServerService>, api: &str, enrollment: &Enrollment) {
    // The HTTP client's timers live on the Server's runtime.
    let _runtime = runtime().enter();
    let client = client();
    loop {
        let Some(service) = host.upgrade() else {
            return;
        };
        if service.enrolled().is_some() || try_code(&service, &client, api, enrollment) {
            return;
        }
        drop(service);
        std::thread::sleep(LOOK_AGAIN);
    }
}

/// A cloud computer that keeps its chat records in the Cloud keeps them as
/// its device, so it must be one before its Agent engine starts: it enrolls
/// first, waiting for its code (looking again every few seconds) as long as
/// it takes. `service` is configured for `api` and is let go once enrolled;
/// the Server proper then connects as the device.
pub fn enroll_first(service: &Arc<ServerService>, api: &str, enrollment: &Enrollment) {
    let _runtime = runtime().enter();
    let client = client();
    while service.enrolled().is_none() && !try_code(service, &client, api, enrollment) {
        std::thread::sleep(LOOK_AGAIN);
    }
    service.dispose();
}

fn client() -> reqwest::Client {
    po_platform::platform::proxy::system(reqwest::Client::builder())
        .redirect_policy(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .build()
        .unwrap_or_default()
}

/// Tries the code on disk once; true once this Server is a device. A code the
/// Cloud refuses leaves the disk; anything else is tried again later.
fn try_code(
    service: &ServerService,
    client: &reqwest::Client,
    api: &str,
    enrollment: &Enrollment,
) -> bool {
    let Ok(code) = std::fs::read_to_string(&enrollment.code_file) else {
        return false;
    };
    match enroll(service, client, api, enrollment, code.trim()) {
        Ok(()) => {
            let _ = std::fs::remove_file(&enrollment.code_file);
            true
        }
        Err(Missed::Refused) => {
            po_platform::diagnosticln!(
                "PuppyOne Host: the Cloud refused this computer's enrollment code"
            );
            let _ = std::fs::remove_file(&enrollment.code_file);
            false
        }
        Err(Missed::Later(error)) => {
            po_platform::diagnosticln!("PuppyOne Host could not enroll yet: {error}");
            false
        }
    }
}

fn enroll(
    service: &ServerService,
    client: &reqwest::Client,
    api: &str,
    enrollment: &Enrollment,
    code: &str,
) -> Result<(), Missed> {
    let mut refused = false;
    let enrolled = service.enroll(
        &enrollment.share,
        SHARED_FOLDER_NAME,
        |public_key, folder| {
            let body = json!({
                "code": code,
                "public_key": public_key,
                "name": enrollment.name,
                "folder_id": folder,
                "folder_name": SHARED_FOLDER_NAME,
            });
            let request = client
                .post(format!("{api}/hosts/devices/enroll"))
                .json(&body)
                .timeout(Duration::from_secs(30))
                .send();
            let response = runtime().block_on(request).map_err(|e| e.to_string())?;
            let status = response.status();
            if status == reqwest::StatusCode::FORBIDDEN {
                refused = true;
                return Err("refused".into());
            }
            if !status.is_success() {
                return Err(format!("the Cloud answered {status}"));
            }
            runtime()
                .block_on(response.json::<Enrolled>())
                .map_err(|e| e.to_string())
        },
    );
    match enrolled {
        Ok(_) => Ok(()),
        Err(_) if refused => Err(Missed::Refused),
        Err(error) => Err(Missed::Later(error)),
    }
}

/// Cloud-backed chat records need a device identity before the engine opens.
pub fn before_records(
    config: &super::config::ServerConfig,
    options: &po_workspace::workspace::hosts::process::ServerProcessOptions,
) -> Result<(), String> {
    use super::config::Records;
    use po_workspace::workspace::hosts::process::state_dir;
    // A new cloud computer keeps its chat records in the Cloud as its device:
    // it enrolls before the engine that keeps them starts.
    if config.records == Records::Cloud
        && let (Some(enrollment), Some(api)) = (&config.enrollment, &config.deployment)
        && ServerService::active_device(&state_dir(&config.data_dir)).is_none()
    {
        let enrolling =
            ServerService::for_enrollment(state_dir(&config.data_dir), &config.version, options);
        enrolling.configure(api)?;
        enroll_first(&enrolling, api, enrollment);
    }
    Ok(())
}
