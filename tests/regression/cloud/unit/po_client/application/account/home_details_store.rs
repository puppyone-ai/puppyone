use super::*;

#[test]
fn plan_claim_finish_backoff_and_prune_work_without_ui() {
    let mut cache = HomeDetailsCore::new(None, None);
    assert!(cache.ensure_scope(Some("https://api.a:u1"), false, false));
    let epoch = cache.epoch();
    let now = 1_700_000_000_000i64;

    let work = cache.plan_and_claim(&[("p1".into(), Some(100))], now, false);
    assert_eq!(work.len(), 1);
    assert!(work[0].2.fetch_previews && work[0].2.fetch_agents);
    // Overlapping claim is deduplicated while in flight.
    assert!(
        cache
            .plan_and_claim(&[("p1".into(), Some(100))], now, false)
            .is_empty()
    );

    // Partial finish: previews succeed, agents transiently fail -> agents backed off.
    let changed = cache.finish_fetch(
        epoch,
        "p1",
        work[0].2,
        Some((
            vec![CachedFilePreview {
                name: "README.md".into(),
                kind: "md".into(),
            }],
            Some(100),
        )),
        None,
        now,
    );
    assert!(changed);
    assert!(
        cache
            .plan_and_claim(&[("p1".into(), Some(100))], now + 5_000, true)
            .is_empty()
    );
    // Past error backoff, agents retry while unchanged previews stay skipped.
    let retry = cache.plan_and_claim(
        &[("p1".into(), Some(100))],
        now + ERROR_BACKOFF_MS + 1,
        true,
    );
    assert_eq!(retry.len(), 1);
    assert!(!retry[0].2.fetch_previews && retry[0].2.fetch_agents);

    // Prune removes vanished project.
    let known = HashSet::new();
    assert!(cache.prune_to_catalog(&known));
    assert!(cache.projects().is_empty());
}

#[test]
fn fetch_plan_skips_unchanged_previews_and_respects_focus_cooldown() {
    let base = 1_700_000_000_000i64;
    let cached = CachedCloudProjectDetails {
        previews: vec![CachedFilePreview {
            name: "README.md".into(),
            kind: "md".into(),
        }],
        previews_modified: Some(12345),
        previews_fetched_ms: base,
        agents: vec![],
        agents_fetched_ms: base,
        ..Default::default()
    };

    let p = fetch_plan(Some(&cached), Some(12345), base + 10_000, false);
    assert!(!p.fetch_previews && !p.fetch_agents);
    let p_focus = fetch_plan(Some(&cached), Some(12345), base + 10_000, true);
    assert!(!p_focus.fetch_previews && !p_focus.fetch_agents);

    let p_focus_agents = fetch_plan(Some(&cached), Some(12345), base + 35_000, true);
    assert!(!p_focus_agents.fetch_previews && p_focus_agents.fetch_agents);

    let p_changed = fetch_plan(Some(&cached), Some(99999), base + 10_000, false);
    assert!(p_changed.fetch_previews && !p_changed.fetch_agents);

    let p_expired = fetch_plan(Some(&cached), Some(12345), base + 11 * 60 * 1000, false);
    assert!(p_expired.fetch_previews && p_expired.fetch_agents);

    let errored = CachedCloudProjectDetails {
        agents_error_ms: base,
        previews_error_ms: base,
        ..Default::default()
    };
    let p_backed_off = fetch_plan(Some(&errored), Some(12345), base + 10_000, true);
    assert!(!p_backed_off.fetch_previews && !p_backed_off.fetch_agents);
    let p_retry = fetch_plan(
        Some(&errored),
        Some(12345),
        base + ERROR_BACKOFF_MS + 1,
        true,
    );
    assert!(p_retry.fetch_previews && p_retry.fetch_agents);
}
