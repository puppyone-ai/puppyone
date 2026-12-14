use super::*;
use core::prelude::v1::test;
use serde_json::json;

fn at(value: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(value)
        .unwrap()
        .with_timezone(&chrono::Utc)
}

#[test]
fn the_rotating_identity_is_stable_within_a_month_and_unlinkable_across_months() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("telemetry").join(IDENTITY);
    let mut store = IdentityStore::new(path.clone(), Box::new(|| [7; 32]));
    assert!(!store.has_stored_identity().unwrap());
    let august = store
        .monthly_anonymous_id(at("2026-08-01T00:00:00Z"))
        .unwrap();
    let late_august = store
        .monthly_anonymous_id(at("2026-08-31T23:59:59Z"))
        .unwrap();
    let september = store
        .monthly_anonymous_id(at("2026-09-01T00:00:00Z"))
        .unwrap();
    let retention = store.retention_anonymous_id().unwrap();
    assert_eq!(august, late_august);
    assert_ne!(august, september);
    for id in [&august, &september] {
        assert!(id.starts_with("m1_") && id.len() == 46, "{id}");
    }
    assert!(retention.starts_with("r1_") && !retention.contains(&august[3..]));
    // HMAC-SHA256 over the scope, keyed by the decoded secret.
    let mut mac = Hmac::<Sha256>::new_from_slice(&[7; 32]).unwrap();
    mac.update(b"puppyone-desktop-telemetry:2026-08");
    assert_eq!(
        august,
        format!("m1_{}", URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes()))
    );
    // Persisted privately, read back by a new store.
    let stored: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(stored["version"], 1);
    assert_eq!(stored["secret"].as_str().unwrap().len(), 43);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }
    let mut reopened = IdentityStore::new(path.clone(), Box::new(|| [9; 32]));
    assert!(reopened.has_stored_identity().unwrap());
    assert_eq!(
        reopened
            .monthly_anonymous_id(at("2026-08-15T00:00:00Z"))
            .unwrap(),
        august
    );
    // Reset deletes the secret; the next ID is a new identity.
    reopened.clear().unwrap();
    assert!(!path.exists());
    assert!(!reopened.has_stored_identity().unwrap());
    assert_ne!(
        reopened
            .monthly_anonymous_id(at("2026-08-15T00:00:00Z"))
            .unwrap(),
        august
    );
}

#[test]
fn documents_normalize_instead_of_failing() {
    let level = Level::Basic;
    assert_eq!(
        Preference::normalize(None, level),
        Preference::default_for(level)
    );
    let stored = json!({"version": 1, "level": "off", "notice_seen_version": 9, "updated_at": "2026-08-27T07:00:00+02:00"});
    assert_eq!(
        Preference::normalize(Some(&stored), level),
        Preference {
            version: 1,
            level: Level::Off,
            notice_seen_version: 0,
            updated_at: Some("2026-08-27T05:00:00.000Z".into()),
        }
    );
    let odd = json!({"version": 1, "level": "verbose", "notice_seen_version": 2, "updated_at": "yesterday"});
    let odd = Preference::normalize(Some(&odd), level);
    assert_eq!(
        (odd.level, odd.notice_seen_version, odd.updated_at),
        (level, 2, None)
    );

    // A fresh cohort keeps its first day only once the event is queued.
    let fresh = json!({"version": 1, "cohort_status": "fresh", "first_run_utc_day": "2026-08-27", "first_run_enqueued": true});
    assert_eq!(
        Lifecycle::normalize(Some(&fresh))
            .unwrap()
            .first_run_utc_day
            .as_deref(),
        Some("2026-08-27")
    );
    let pending = json!({"version": 1, "cohort_status": "fresh", "first_run_utc_day": "2026-08-27", "first_run_enqueued": false});
    assert_eq!(
        Lifecycle::normalize(Some(&pending)),
        Some(Lifecycle::initial(true))
    );
    let contradictory =
        json!({"version": 1, "cohort_status": "baseline", "first_run_enqueued": false});
    assert_eq!(Lifecycle::normalize(Some(&contradictory)), None);
    let neutral = Lifecycle::neutral();
    assert_eq!(
        (
            neutral.cohort_status,
            neutral.first_run_utc_day,
            neutral.first_run_enqueued
        ),
        (Cohort::Baseline, None, true)
    );

    let event = contract::daily_active(&contract::EventInput {
        activity_day: "2026-08-27",
        anonymous_id: "m1_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        app_version: "0.4.0",
        architecture: "arm64",
        event_id: "123e4567-e89b-42d3-a456-426614174000",
        os_major: "15",
        platform: "darwin",
        retention_id: None,
    })
    .unwrap();
    let mut events: Vec<Value> = (0..40)
        .map(|_| serde_json::to_value(&event).unwrap())
        .collect();
    events.push(json!({"event": "desktop_daily_active", "workspace": "/x"}));
    let queue = Queue::normalize(Some(
        &json!({"version": 1, "last_enqueued_utc_day": "2026-08-27T07:00", "events": events}),
    ));
    assert_eq!(
        (queue.events.len(), queue.last_enqueued_utc_day),
        (MAX_QUEUED, None)
    );
    assert_eq!(
        Queue::normalize(Some(&json!({"version": 2}))),
        Queue::empty()
    );
}

#[test]
fn a_fresh_cohort_persists_on_its_own_and_neutralizing_forgets_its_day() {
    let dir = tempfile::tempdir().unwrap();
    let file = JsonFile::new(dir.path().join(LIFECYCLE));
    assert_eq!(file.read().unwrap(), None);
    let fresh = Lifecycle::initial(true);
    file.write(&fresh).unwrap();
    assert_eq!(
        Lifecycle::normalize(file.read().unwrap().as_ref()),
        Some(fresh)
    );
    // The cohort is its own document: no identity is created for it.
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    assert_eq!(
        serde_json::to_value(Lifecycle::neutral()).unwrap(),
        json!({"version": 1, "cohort_status": "baseline", "first_run_utc_day": null, "first_run_enqueued": true})
    );
}
#[test]
fn a_missing_or_damaged_file_reads_as_absent_and_writes_replace_it_whole() {
    let dir = tempfile::tempdir().unwrap();
    let file = JsonFile::new(dir.path().join("x").join(QUEUE));
    assert_eq!(file.read().unwrap(), None);
    file.write(&Queue::empty()).unwrap();
    let text = std::fs::read_to_string(dir.path().join("x").join(QUEUE)).unwrap();
    assert_eq!(
        text,
        "{\n  \"version\": 1,\n  \"last_enqueued_utc_day\": null,\n  \"events\": []\n}\n"
    );
    std::fs::write(dir.path().join("x").join(QUEUE), "{not json").unwrap();
    assert_eq!(file.read().unwrap(), None);
    file.remove().unwrap();
    file.remove().unwrap();
    assert!(!file.exists());
    // No temp files are left behind.
    assert_eq!(std::fs::read_dir(dir.path().join("x")).unwrap().count(), 0);
}
