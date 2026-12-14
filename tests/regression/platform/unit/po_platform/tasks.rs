use super::*;
use std::sync::mpsc;

fn request(scope: &str, instance: &str, priority: Priority) -> Request {
    Request {
        owner: Owner::new(scope, instance, 1),
        kind: "test",
        input_bytes: 1,
        max_input_bytes: 10,
        priority,
    }
}
fn fast() -> Policy {
    Policy {
        queue_timeout: Duration::from_millis(400),
        exit_timeout: Duration::from_millis(100),
        ..POLICY
    }
}

#[test]
fn policy_matches_the_product_version_one() {
    assert_eq!(POLICY.version, 1);
    assert_eq!(
        (
            POLICY.max_active,
            POLICY.max_per_owner,
            POLICY.max_per_scope
        ),
        (4, 1, 2)
    );
    assert_eq!(
        (
            POLICY.max_background,
            POLICY.max_queued,
            POLICY.max_background_queued
        ),
        (1, 32, 8)
    );
    assert_eq!(POLICY.max_queued_bytes, 134_217_728);
    assert_eq!(POLICY.queue_timeout, Duration::from_secs(30));
    assert_eq!(POLICY.start_timeout, Duration::from_secs(5));
    assert_eq!(POLICY.exit_timeout, Duration::from_secs(2));
    assert_eq!(POLICY.aging, Duration::from_secs(5));
}

#[test]
fn input_over_its_own_budget_is_refused_before_queueing() {
    let s = Scheduler::new(fast());
    let mut r = request("w", "a", Priority::Interactive);
    r.input_bytes = 11;
    assert_eq!(s.acquire(r).err(), Some(Rejection::OverBudget));
    assert!(s.snapshot().is_empty());
}

#[test]
fn one_owner_runs_one_task_and_one_scope_two() {
    let s = Scheduler::new(fast());
    let a = s.acquire(request("w", "a", Priority::Interactive)).unwrap();
    let b = s.acquire(request("w", "b", Priority::Interactive)).unwrap();
    // A third instance of the same scope waits for a slot.
    let (tx, rx) = mpsc::channel();
    let s2 = s.clone();
    let waiter = std::thread::spawn(move || {
        let lease = s2.acquire(request("w", "c", Priority::Interactive));
        tx.send(()).unwrap();
        lease.map(|_| ())
    });
    assert!(rx.recv_timeout(Duration::from_millis(80)).is_err());
    assert_eq!(
        s.snapshot()
            .iter()
            .filter(|e| e.state == State::Queued)
            .count(),
        1
    );
    // Another scope still starts at once (max_active 4).
    let other = s.acquire(request("x", "a", Priority::Interactive)).unwrap();
    drop(a);
    rx.recv_timeout(Duration::from_millis(300)).unwrap();
    assert!(waiter.join().unwrap().is_ok());
    drop((b, other));
    assert!(s.snapshot().is_empty());
}

#[test]
fn background_has_one_slot_and_a_bounded_queue() {
    let s = Scheduler::new(Policy {
        max_background_queued: 1,
        ..fast()
    });
    let first = s.acquire(request("w", "a", Priority::Background)).unwrap();
    let s2 = s.clone();
    let queued = std::thread::spawn(move || {
        s2.acquire(request("x", "b", Priority::Background))
            .map(|_| ())
    });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        s.acquire(request("y", "c", Priority::Background)).err(),
        Some(Rejection::QueueFull)
    );
    // Interactive work is not blocked by the background slot.
    drop(s.acquire(request("z", "d", Priority::Interactive)).unwrap());
    drop(first);
    assert!(queued.join().unwrap().is_ok());
}

#[test]
fn queued_jobs_time_out_and_byte_budget_is_enforced() {
    let s = Scheduler::new(Policy {
        max_active: 1,
        max_queued_bytes: 5,
        ..fast()
    });
    let hold = s.acquire(request("w", "a", Priority::Interactive)).unwrap();
    let started = Instant::now();
    assert_eq!(
        s.acquire(request("x", "b", Priority::Interactive)).err(),
        Some(Rejection::TimedOut)
    );
    assert!(started.elapsed() >= Duration::from_millis(350));
    let mut big = request("x", "c", Priority::Interactive);
    big.input_bytes = 6;
    big.max_input_bytes = 10;
    assert_eq!(s.acquire(big).err(), Some(Rejection::QueueFull));
    drop(hold);
}

#[test]
fn retire_cancels_queued_and_waits_for_running_exit() {
    let s = Scheduler::new(Policy {
        max_active: 1,
        ..fast()
    });
    let running = s.acquire(request("w", "a", Priority::Interactive)).unwrap();
    let s2 = s.clone();
    let queued = std::thread::spawn(move || {
        s2.acquire(request("w", "b", Priority::Interactive))
            .map(|_| ())
    });
    std::thread::sleep(Duration::from_millis(40));
    // The running lease never drops in time: exit is not confirmed.
    let unconfirmed = s.retire("w", None, None).unwrap_err();
    assert_eq!(unconfirmed.len(), 1);
    assert_eq!(unconfirmed[0].state, State::ExitUnconfirmed);
    assert!(running.cancelled());
    assert_eq!(queued.join().unwrap().err(), Some(Rejection::Cancelled));
    // Its drop is the receipt that frees the slot.
    drop(running);
    assert!(s.snapshot().is_empty());
    assert!(s.retire("w", None, None).is_ok());
}

#[test]
fn generation_retirement_spares_the_current_input() {
    let s = Scheduler::new(fast());
    let mut old = request("w", "a", Priority::Interactive);
    old.owner.generation = 1;
    let lease = s.acquire(old).unwrap();
    let mut other = request("w", "b", Priority::Interactive);
    other.owner.generation = 2;
    let current = s.acquire(other).unwrap();
    let s2 = s.clone();
    let retire = std::thread::spawn(move || s2.retire("w", None, Some(1)));
    let deadline = Instant::now() + Duration::from_millis(500);
    while !lease.cancelled() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(lease.cancelled() && !current.cancelled());
    drop(lease);
    assert!(retire.join().unwrap().is_ok());
}

#[test]
fn a_closing_window_holds_new_admission() {
    let s = Scheduler::new(fast());
    let hold = s.hold_admission();
    assert_eq!(
        s.acquire(request("w", "a", Priority::Interactive)).err(),
        Some(Rejection::Closing)
    );
    drop(hold);
    assert!(s.acquire(request("w", "a", Priority::Interactive)).is_ok());
}

#[test]
fn interactive_starts_before_background_and_owners_rotate() {
    let s = Scheduler::new(Policy {
        max_active: 1,
        max_per_scope: 4,
        ..fast()
    });
    let gate = s
        .acquire(request("w", "gate", Priority::Interactive))
        .unwrap();
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut threads = Vec::new();
    for (name, priority) in [("bg", Priority::Background), ("ui", Priority::Interactive)] {
        let (s, order) = (s.clone(), order.clone());
        threads.push(std::thread::spawn(move || {
            let lease = s.acquire(request("w", name, priority)).unwrap();
            order.lock().unwrap().push(name);
            std::thread::sleep(Duration::from_millis(10));
            drop(lease);
        }));
        std::thread::sleep(Duration::from_millis(30));
    }
    drop(gate);
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(*order.lock().unwrap(), vec!["ui", "bg"]);
}
