use super::*;
use russh::keys::signature::Verifier as _;

const ACCOUNT: &str = "1e8a6c52-2222-4b3a-9c3f-6b5a4c3d2e1f";
const DEVICE: &str = "0d9b7f61-1111-4c2a-8b2e-7a6b5c4d3e2f";

#[test]
fn a_client_can_sign_for_a_remote_server_without_a_local_server_profile() {
    let temp = tempfile::tempdir().unwrap();
    let identity = DeviceIdentity::new(
        temp.path().join("client-access/identity.json"),
        Box::new(MemoryKeys::default()),
        "https://example.test/api/v1",
    );
    let mut first = None;
    assert!(identity.register_client(ACCOUNT, "Phone", "ios", |body| {
        first = Some(body);
        Err("lost reply".into())
    }).is_err());
    let first = first.unwrap();
    let owner = identity.register_client(ACCOUNT, "Phone", "ios", |body| {
        assert_eq!(body["platform"], "ios");
        assert_eq!(first["public_key"], body["public_key"]);
        assert!(body.get("identity").is_none());
        Ok(DEVICE.into())
    }).unwrap();
    let public = first["public_key"].as_str().unwrap();
    let verifying = russh::keys::ssh_key::public::Ed25519PublicKey(
        STANDARD.decode(public).unwrap().try_into().unwrap());
    let verify = |text: &str, raw: &str| {
        let sig = russh::keys::ssh_key::Signature::new(russh::keys::ssh_key::Algorithm::Ed25519,
            STANDARD.decode(raw).unwrap()).unwrap();
        verifying.verify(text.as_bytes(), &sig).is_ok()
    };
    let timestamp = first["timestamp"].as_u64().unwrap();
    assert!(verify(&format!("puppyone-client-v1\n{ACCOUNT}\n{public}\nios\n{timestamp}\nPhone"),
        first["signature"].as_str().unwrap()));
    let headers = identity.client_proof_headers(&owner, "screen", OTHER).unwrap();
    assert_eq!(headers[0].1, format!("client:{DEVICE}"));
    let time = headers[1].1.parse().unwrap();
    assert!(verify(&caller_request_payload(ACCOUNT, &headers[0].1, "screen", OTHER, time), &headers[2].1));
    assert!(!verify(&caller_request_payload(ACCOUNT, DEVICE, "screen", OTHER, time), &headers[2].1));
    assert!(!temp.path().join("host-service").exists());
    assert!(identity.forget(&owner));
    assert!(identity.register_client(ACCOUNT, "Phone", "ios", |_| panic!("silent rejoin")).is_err());
}

/// One key per account here: a lost reply registers the same key again,
/// the key signs as the Cloud checks, and revocation forgets it.
#[test]
fn a_device_registers_once_per_account_and_signs_with_its_key() {
    let temp = tempfile::tempdir().unwrap();
    let identity = DeviceIdentity::new(
        temp.path().join("host-device-identity.json"),
        Box::new(MemoryKeys::default()),
        "https://api.puppyone.ai/api/v1",
    );
    let sent = Mutex::new(Vec::<String>::new());
    assert!(
        identity
            .register(ACCOUNT, |key| {
                sent.lock().unwrap().push(key.into());
                Err("lost".into())
            })
            .is_err()
    );
    let owner = identity
        .register(ACCOUNT, |key| {
            sent.lock().unwrap().push(key.into());
            Ok(DEVICE.into())
        })
        .unwrap();
    let sent = sent.into_inner().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1], "the same key after a lost reply");
    assert_eq!(identity.existing_for(ACCOUNT), Some(owner.clone()));
    // Registered: no new request.
    assert_eq!(
        identity
            .register(ACCOUNT, |_| panic!("registered"))
            .unwrap(),
        owner
    );
    let signature = STANDARD
        .decode(identity.sign(&owner, "puppyone-device-v1\nx").unwrap())
        .unwrap();
    let public: [u8; 32] = STANDARD.decode(&sent[0]).unwrap().try_into().unwrap();
    let verifying = russh::keys::ssh_key::public::Ed25519PublicKey(public);
    let signature =
        russh::keys::ssh_key::Signature::new(russh::keys::ssh_key::Algorithm::Ed25519, signature)
            .unwrap();
    assert!(
        verifying
            .verify(b"puppyone-device-v1\nx", &signature)
            .is_ok()
    );
    let text = std::fs::read_to_string(temp.path().join("host-device-identity.json")).unwrap();
    assert!(!text.contains("private"), "only public parts on disk");
    // It signs only for its own account's device.
    let other_account = Owner {
        account_id: OTHER.into(),
        device_id: DEVICE.into(),
    };
    let other_device = Owner {
        account_id: ACCOUNT.into(),
        device_id: OTHER.into(),
    };
    assert!(identity.sign(&other_account, "x").is_err());
    assert!(identity.sign(&other_device, "x").is_err());
    // Another account here never reuses this identity.
    let mut second = None;
    identity
        .register(OTHER, |key| {
            second = Some(key.to_owned());
            Ok(OTHER.into())
        })
        .unwrap();
    assert_ne!(second.as_deref(), Some(sent[0].as_str()));
    assert!(identity.register("nobody", |_| Ok(DEVICE.into())).is_err());
    // Forgetting another account's device leaves this one; forgetting
    // this one takes its key, and a later share registers a new key.
    assert!(!identity.forget(&other_account));
    assert!(identity.forget(&owner));
    assert!(identity.existing_for(ACCOUNT).is_none());
    assert!(identity.key(&owner).is_err());
    assert!(identity.existing_for(OTHER).is_some());
    let mut renewed = None;
    identity
        .register(ACCOUNT, |key| {
            renewed = Some(key.to_owned());
            Ok(DEVICE.into())
        })
        .unwrap();
    assert_ne!(renewed.as_deref(), Some(sent[0].as_str()));
}
const OTHER: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

#[test]
fn simultaneous_desktop_and_server_registration_share_one_identity_and_revocation() {
    use std::sync::{
        Barrier,
        atomic::{AtomicUsize, Ordering},
    };
    let temp = tempfile::tempdir().unwrap();
    let open = || DeviceIdentity::new(
        temp.path().join("identity.json"), Box::new(MemoryKeys::default()), "test",
    );
    let calls = AtomicUsize::new(0);
    let start = Barrier::new(2);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                let client = open();
                start.wait();
                let owner = client
                    .register_for(ACCOUNT, false, |_| {
                        calls.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(25));
                        Ok(DEVICE.into())
                    })
                    .unwrap();
                assert_eq!(owner.device_id, DEVICE);
            });
        }
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let owner = open().existing_for(ACCOUNT).unwrap();
    assert!(open().forget(&owner));
    assert!(
        open()
            .register_for(ACCOUNT, false, |_| panic!("no automatic rejoin"))
            .is_err()
    );
    assert_eq!(
        open()
            .register(ACCOUNT, |_| Ok(OTHER.into()))
            .unwrap()
            .device_id,
        OTHER
    );
}

#[test]
fn lost_rotation_reply_reuses_the_verified_successor_and_keeps_the_machine() {
    let dir = tempfile::tempdir().unwrap();
    let id = DeviceIdentity::new(
        dir.path().join("device.json"),
        Box::new(MemoryKeys::default()),
        "api",
    );
    let owner = id.register(ACCOUNT, |_| Ok(DEVICE.into())).unwrap();
    let first = id.sign(&owner, "test").unwrap();
    let mut requested = None;
    assert!(
        id.refresh(&owner, "CNM", "win32", true, |body| {
            let p = &body["refresh"];
            let previous = p["previous_key"].as_str().unwrap();
            let next = body["public_key"].as_str().unwrap();
            assert_ne!(previous, next);
            let data = format!(
                "puppyone-machine-v1\n{ACCOUNT}\n{DEVICE}\n{previous}\n{next}\nwin32\n{}\nCNM",
                p["timestamp"]
            );
            for (public, signature) in [(previous, "signature"), (next, "successor_signature")] {
                let bytes = STANDARD.decode(public).unwrap().try_into().unwrap();
                let key = russh::keys::ssh_key::public::Ed25519PublicKey(bytes);
                let sig = russh::keys::ssh_key::Signature::new(
                    russh::keys::ssh_key::Algorithm::Ed25519,
                    STANDARD.decode(p[signature].as_str().unwrap()).unwrap(),
                )
                .unwrap();
                assert!(key.verify(data.as_bytes(), &sig).is_ok());
            }
            requested = Some(next.to_owned());
            Err("reply lost".into())
        })
        .is_err()
    );
    assert_eq!(id.sign(&owner, "test").unwrap(), first);
    assert!(
        id.refresh(&owner, "CNM", "win32", false, |_| Ok(ACCOUNT.into()))
            .is_err()
    );
    assert!(
        id.refresh(&owner, "CNM", "win32", false, |body| {
            assert_eq!(body["public_key"].as_str(), requested.as_deref());
            Ok(DEVICE.into())
        })
        .unwrap()
    );
    assert_ne!(id.sign(&owner, "test").unwrap(), first);
    assert_eq!(id.existing_for(ACCOUNT), Some(owner.clone()));
    assert!(
        !id.refresh(&owner, "CNM", "win32", false, |_| panic!("already current"))
            .unwrap()
    );
    assert!(id.forget(&owner));
    assert!(
        id.refresh(&owner, "CNM", "win32", true, |_| panic!("removed"))
            .is_err()
    );
}

#[test]
fn history_requires_both_local_keys_and_preserves_active_identity_and_grants() {
    let dir = tempfile::tempdir().unwrap();
    let old_file = dir.path().join("previous.json");
    let file = dir.path().join("current.json");
    let mut identity = DeviceIdentity::new(old_file.clone(), Box::<MemoryKeys>::default(), "api/");
    let old = identity.register(ACCOUNT, |_| Ok(OTHER.into())).unwrap();
    let saved = std::fs::read(&old_file).unwrap();
    identity.file = file.clone();
    identity.previous = Some(old_file.clone());
    // A passive caller must not create another identity across roots.
    assert!(identity.register_for(ACCOUNT, false, |_| panic!()).is_err());
    assert_eq!(
        identity.recovery(ACCOUNT).unwrap().unwrap().previous,
        Some(old.clone())
    );
    let current = identity.register(ACCOUNT, |_| Ok(DEVICE.into())).unwrap();
    assert!(identity.recovery(ACCOUNT).unwrap().is_none());
    assert!(!identity.allow_initial_home(&current));
    let active = std::fs::read(&file).unwrap();
    assert_eq!(identity.previous_registration(&current), Some(old.clone()));
    assert_eq!(identity.existing_for(ACCOUNT), Some(current.clone()));
    assert!(identity.sign(&old, "test").is_err());
    assert_eq!(std::fs::read(&old_file).unwrap(), saved);
    assert_eq!(std::fs::read(&file).unwrap(), active);

    let records: Vec<Record> = serde_json::from_slice(&saved).unwrap();
    let original = &records[0];
    for change in [
        "account",
        "deployment",
        "public key",
        "revoked",
        "same",
        "ambiguous",
    ] {
        let mut other = original.clone();
        match change {
            "account" => other.account_id = OTHER.into(),
            "deployment" => other.deployment = "staging".into(),
            "public key" => other.public_key = "invalid".into(),
            "revoked" => other.removed = true,
            "same" => other.device_id = Some(DEVICE.to_ascii_uppercase()),
            _ => {}
        }
        let mut rows = vec![other];
        if change == "ambiguous" {
            rows.push(original.clone());
        }
        std::fs::write(&old_file, serde_json::to_vec(&rows).unwrap()).unwrap();
        assert!(
            identity.previous_registration(&current).is_none(),
            "{change}"
        );
    }
    std::fs::write(&old_file, saved).unwrap();
    identity.keys.delete(&original.key_item).unwrap();
    assert!(identity.previous_registration(&current).is_none());
    assert!(identity.sign(&current, "test").is_ok());
    assert!(identity.forget(&current));
    assert!(identity.register_for(ACCOUNT, false, |_| panic!()).is_err());
}

#[test]
fn an_interrupted_rejoin_reuses_its_key_only_after_an_explicit_retry() {
    let temp = tempfile::tempdir().unwrap();
    let id = DeviceIdentity::new(
        temp.path().join("device.json"),
        Box::<MemoryKeys>::default(),
        "api",
    );
    let owner = id.register(ACCOUNT, |_| Ok(DEVICE.into())).unwrap();
    assert!(id.forget(&owner));
    let mut pending = String::new();
    assert!(
        id.register(ACCOUNT, |key| {
            pending = key.to_owned();
            Err("lost reply".to_owned())
        })
        .is_err()
    );
    assert!(id.recovery(ACCOUNT).unwrap().is_some());
    assert!(id.register_for(ACCOUNT, false, |_| panic!()).is_err());
    let next = id
        .register(ACCOUNT, |key| {
            assert_eq!(key, pending);
            Ok(OTHER.into())
        })
        .unwrap();
    assert!(!id.allow_initial_home(&next));
    assert!(id.recovery(ACCOUNT).unwrap().is_none());
}

#[test]
fn binding_upgrades_in_place_and_rejoin_preserves_only_the_profile_proof() {
    let temp = tempfile::tempdir().unwrap();
    let identity = DeviceIdentity::new(
        temp.path().join("identity.json"),
        Box::new(MemoryKeys::default()),
        "test",
    );
    let profile = uuid::Uuid::new_v4();
    let label = Some(("STEVE".to_owned(), "darwin".to_owned()));
    let original = identity.register(ACCOUNT, |_| Ok(DEVICE.into())).unwrap();
    let bind = |registration: &str| {
        let mut keys = None;
        let owner = identity.register_named(ACCOUNT, true, label.clone(), Some(profile), |key, proof| {
            let proof = proof.unwrap();
            assert_eq!(proof["device_id"], serde_json::json!(profile));
            let continuity = proof["identity_key"].as_str().unwrap();
            assert_ne!(key, continuity);
            let timestamp = proof["timestamp"].as_u64().unwrap();
            let message = format!("puppyone-device-id-v1\n{ACCOUNT}\n{profile}\n{key}\n{continuity}\ndarwin\n{timestamp}\nSTEVE");
            for (pubkey, field) in [(key,"signature"), (continuity,"identity_signature")] {
                let public = STANDARD.decode(pubkey).unwrap().try_into().unwrap();
                let signature = russh::keys::ssh_key::Signature::new(russh::keys::ssh_key::Algorithm::Ed25519,
                    STANDARD.decode(proof[field].as_str().unwrap()).unwrap()).unwrap();
                russh::keys::ssh_key::public::Ed25519PublicKey(public).verify(message.as_bytes(), &signature).unwrap();
            }
            keys = Some((key.to_owned(), continuity.to_owned()));
            Ok(registration.to_owned())
        }).unwrap();
        (owner, keys.unwrap())
    };
    let (owner, (grant, continuity)) = bind(DEVICE);
    assert_eq!(owner, original);
    assert!(
        identity
            .register_named(
                ACCOUNT,
                false,
                label.clone(),
                Some(uuid::Uuid::new_v4()),
                |_, _| unreachable!()
            )
            .is_err()
    );
    assert!(identity.forget(&owner));
    assert!(
        identity
            .register_named(
                ACCOUNT,
                false,
                label.clone(),
                Some(profile),
                |_, _| unreachable!()
            )
            .is_err()
    );
    let (new_owner, (next, same)) = bind(&uuid::Uuid::new_v4().to_string());
    assert_ne!(owner, new_owner);
    assert_ne!(grant, next);
    assert_eq!(continuity, same);
    assert!(!identity.allow_initial_home(&new_owner));
}
