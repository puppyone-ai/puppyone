use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn small() -> Policy {
    Policy {
        application: 3,
        window: 2,
        project: 2,
        concurrent_starts: 2,
        ..POLICY
    }
}

#[test]
fn defaults_match_the_product_budget() {
    assert_eq!(
        (
            POLICY.application,
            POLICY.window,
            POLICY.project,
            POLICY.concurrent_starts
        ),
        (24, 16, 12, 4)
    );
    assert_eq!(POLICY.renderer_rss, 805_306_368);
    assert_eq!(POLICY.application_rss, 4_294_967_296);
    assert_eq!(POLICY.window_rss, 3_221_225_472);
    assert_eq!(POLICY.project_rss, 2_147_483_648);
    assert_eq!(POLICY.reservation, 134_217_728);
    assert_eq!(POLICY.sustained_cpu, Duration::from_secs(30));
    assert_eq!(
        (
            POLICY.startup_timeout,
            POLICY.heartbeat_timeout,
            POLICY.close_timeout
        ),
        (
            Duration::from_secs(30),
            Duration::from_secs(15),
            Duration::from_secs(10)
        )
    );
}

#[test]
fn counts_are_admitted_per_application_window_project_and_start() {
    let b = Budget::new(small());
    let a = b.reserve("a", "w1", "p1", "terminal").unwrap();
    assert_eq!(
        b.reserve("a", "w1", "p1", "terminal").err(),
        Some(Refusal::Duplicate)
    );
    let c = b.reserve("c", "w1", "p1", "terminal").unwrap();
    // Two starting hosts fill concurrent starts.
    assert_eq!(
        b.reserve("d", "w2", "p2", "agent").err(),
        Some(Refusal::Exhausted)
    );
    a.ready();
    c.ready();
    // Window w1 already holds two.
    assert_eq!(
        b.reserve("e", "w1", "p9", "agent").err(),
        Some(Refusal::Exhausted)
    );
    let d = b.reserve("d", "w2", "p2", "agent").unwrap();
    d.ready();
    // Application limit of three.
    assert_eq!(
        b.reserve("f", "w3", "p3", "agent").err(),
        Some(Refusal::Exhausted)
    );
    drop(a);
    assert!(b.reserve("f", "w3", "p3", "agent").is_ok());
}

#[test]
fn a_host_over_memory_or_sustained_cpu_is_reported_once() {
    let b = Budget::new(POLICY);
    let hits = Arc::new(AtomicUsize::new(0));
    let lease = b.reserve("t", "w", "p", "terminal").unwrap();
    let h = hits.clone();
    lease.bind_process(10, Role::Utility, move |code| {
        assert_eq!(code, Exceeded::Cpu);
        h.fetch_add(1, Ordering::SeqCst);
    });
    let start = Instant::now();
    for i in 0..=16u64 {
        let now = start + Duration::from_secs(2 * i);
        b.sample(
            &[Metric {
                pid: 10,
                rss: 10 * MIB,
                cpu_percent: 99.,
            }],
            now,
        );
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    let mem = b.reserve("m", "w", "p", "agent").unwrap();
    let h = hits.clone();
    mem.bind_process(11, Role::Utility, move |code| {
        assert_eq!(code, Exceeded::Memory);
        h.fetch_add(1, Ordering::SeqCst);
    });
    b.sample(
        &[Metric {
            pid: 11,
            rss: 900 * MIB,
            cpu_percent: 1.,
        }],
        start,
    );
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}

#[test]
fn renderer_hosts_use_the_renderer_memory_budget() {
    let b = Budget::new(Policy {
        renderer_rss: 100 * MIB,
        ..POLICY
    });
    let lease = b.reserve("web", "w", "p", "html").unwrap();
    let hit = Arc::new(AtomicUsize::new(0));
    let h = hit.clone();
    lease.bind_process(5, Role::Renderer, move |code| {
        assert_eq!(code, Exceeded::Memory);
        h.fetch_add(1, Ordering::SeqCst);
    });
    b.sample(
        &[Metric {
            pid: 5,
            rss: 150 * MIB,
            cpu_percent: 0.,
        }],
        Instant::now(),
    );
    assert_eq!(hit.load(Ordering::SeqCst), 1);
}

#[test]
fn gaps_in_sampling_reset_sustained_cpu() {
    let b = Budget::new(POLICY);
    let lease = b.reserve("t", "w", "p", "terminal").unwrap();
    let fired = Arc::new(AtomicUsize::new(0));
    let f = fired.clone();
    lease.bind_process(10, Role::Utility, move |_| {
        f.fetch_add(1, Ordering::SeqCst);
    });
    let start = Instant::now();
    // 32 seconds of high CPU but with a 6-second hole in the middle.
    for t in [0u64, 2, 4, 6, 8, 10, 12, 14, 20, 22, 24, 26, 28, 30, 32] {
        b.sample(
            &[Metric {
                pid: 10,
                rss: MIB,
                cpu_percent: 99.,
            }],
            start + Duration::from_secs(t),
        );
    }
    assert_eq!(fired.load(Ordering::SeqCst), 0);
}

#[test]
fn terminate_asks_the_host_to_stop_and_keeps_the_lease_until_exit() {
    let b = Budget::new(Policy {
        close_timeout: Duration::from_millis(30),
        ..POLICY
    });
    let lease = b.reserve("t", "w", "p", "terminal").unwrap();
    let stops = Arc::new(AtomicUsize::new(0));
    let s = stops.clone();
    lease.bind_process(1, Role::Utility, move |code| {
        assert_eq!(code, Exceeded::Terminated);
        s.fetch_add(1, Ordering::SeqCst);
    });
    assert_eq!(b.snapshot()[0].cleanup, Cleanup::Pending);
    assert!(b.terminate("t"));
    assert_eq!(stops.load(Ordering::SeqCst), 1);
    assert_eq!(b.snapshot()[0].cleanup, Cleanup::Running);
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(b.snapshot()[0].cleanup, Cleanup::Unconfirmed);
    // Retry asks again; the confirmed exit releases the lease.
    assert!(b.terminate("t"));
    drop(lease);
    assert!(b.snapshot().is_empty());
    assert!(!b.terminate("t"));
}

#[test]
fn aggregate_pressure_closes_only_the_largest_and_waits_for_release() {
    let b = Budget::new(Policy {
        project_rss: 1024 * MIB,
        utility_rss: 4096 * MIB,
        ..POLICY
    });
    let closed = Arc::new(Mutex::new(Vec::new()));
    let mut leases = Vec::new();
    for (key, pid) in [("a", 1u32), ("b", 2)] {
        let lease = b.reserve(key, "w", "p", "agent").unwrap();
        let c = closed.clone();
        lease.bind_process(pid, Role::Utility, move |code| {
            c.lock().unwrap().push((pid, code));
        });
        leases.push(lease);
    }
    let now = Instant::now();
    let metrics = [
        Metric {
            pid: 1,
            rss: 300 * MIB,
            cpu_percent: 0.,
        },
        Metric {
            pid: 2,
            rss: 800 * MIB,
            cpu_percent: 0.,
        },
    ];
    b.sample(&metrics, now);
    b.sample(&metrics, now + Duration::from_secs(2));
    assert_eq!(
        *closed.lock().unwrap(),
        vec![(2, Exceeded::AggregateMemory)]
    );
    // After the largest releases, the remaining host is under budget.
    leases.pop();
    b.sample(&metrics[..1], now + Duration::from_secs(4));
    assert_eq!(closed.lock().unwrap().len(), 1);
}
