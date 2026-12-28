use super::*;

fn sample(kbps: u32, congested: bool) -> Report {
    Report {
        video_demand_kbps: 4000,
        path_kbps: Some(kbps),
        congested,
    }
}

fn members(count: u32) -> HashMap<String, Participant> {
    let mut streams = HashMap::from([("primary".to_string(), Participant::new(false))]);
    for n in 0..count {
        streams.insert(n.to_string(), Participant::new(true));
    }
    streams
}

#[test]
fn one_budget_counts_the_path_once_and_recovers_when_previews_leave() {
    let now = Instant::now();
    for count in 1..=3 {
        let mut streams = members(count);
        assert_eq!(
            allocate(&streams, false, now).video_kbps
                + count * allocate(&streams, true, now).video_kbps,
            START
        );
        for m in streams.values_mut() {
            m.update(sample(4_000, false), now);
        }
        let main = allocate(&streams, false, now).video_kbps;
        let preview = allocate(&streams, true, now).video_kbps;
        assert_eq!(main + preview * count, 3400);
        assert!(main >= 2720);
        assert!((Limit::MIN_PREVIEW..=PREVIEW_MAX).contains(&preview));
        streams.retain(|_, p| !p.preview);
        assert_eq!(allocate(&streams, false, now), Limit::UNLIMITED);
    }
}

#[test]
fn weak_or_stale_feedback_yields_to_the_primary_and_a_fresh_sample_resumes() {
    let now = Instant::now();
    let mut streams = members(3);
    let update = |streams: &mut HashMap<String, Participant>, rate: u32, t| {
        for m in streams.values_mut() {
            m.update(sample(rate, false), t)
        }
    };
    update(&mut streams, 10_000, now);
    assert_eq!(allocate(&streams, true, now).video_kbps, 600);
    streams
        .get_mut("1")
        .unwrap()
        .update(sample(5000, true), now);
    assert_eq!(allocate(&streams, true, now).video_kbps, Limit::MIN_PREVIEW);
    update(&mut streams, 800, now);
    assert_eq!(allocate(&streams, true, now).video_kbps, 0);
    assert_eq!(allocate(&streams, false, now).video_kbps, 680);
    let late = now + FRESH;
    assert_eq!(allocate(&streams, true, late).video_kbps, 0);
    assert_eq!(allocate(&streams, false, late).video_kbps, PRIMARY_FLOOR);
    update(&mut streams, 4_000, late);
    assert!(allocate(&streams, true, late).video_kbps > Limit::MIN_PREVIEW);
    streams.remove("primary");
    assert_eq!(allocate(&streams, true, late).video_kbps, 0);
}

#[test]
fn local_budget_messages_are_distinct_from_signaling_or_lease_events() {
    use puppyone_stream::signaling::IncomingSignal;
    use serde_json::{from_value, json, to_value};
    let limit = Limit { video_kbps: 250 };
    let report = sample(2400, false);
    assert_eq!(
        from_value::<Limit>(to_value(limit).unwrap()).unwrap(),
        limit
    );
    assert_eq!(
        from_value::<Report>(to_value(report).unwrap()).unwrap(),
        report
    );
    assert!(from_value::<IncomingSignal>(to_value(limit).unwrap()).is_err());
    for ty in ["renew", "offer", "ice", "ready", "answer", "take_control"] {
        assert!(from_value::<Limit>(json!({"type":ty,"video_kbps":0})).is_err());
        let mut extra = to_value(report).unwrap();
        extra["type"] = json!(ty);
        assert!(from_value::<Report>(extra).is_err());
    }
}

#[test]
fn loss_backoff_beats_a_stale_bandwidth_estimate_and_pauses_all_previews() {
    let t = Instant::now();
    let mut group = members(3);
    let mut report = sample(10000, true);
    report.video_demand_kbps = PRIMARY_FLOOR;
    group.get_mut("primary").unwrap().update(report, t);
    assert_eq!(allocate(&group, false, t).video_kbps, PRIMARY_FLOOR);
    assert_eq!(allocate(&group, true, t).video_kbps, 0);
    group
        .get_mut("primary")
        .unwrap()
        .update(sample(2000, false), t);
    assert_eq!(allocate(&group, true, t).video_kbps, Limit::MIN_PREVIEW);
}
