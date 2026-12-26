use super::*;

#[test]
fn only_transport_and_transient_server_failures_recover() {
    assert!(recoverable(&AuthError::Unavailable));
    assert!(recoverable(&AuthError::Timeout));
    for status in [408, 500, 502, 503, 504] {
        assert!(
            recoverable(&AuthError::Response(status, None, Default::default())),
            "{status}"
        );
    }
    for error in [
        AuthError::Http(401),
        AuthError::Http(403),
        AuthError::Http(404),
        AuthError::Http(426),
        AuthError::Response(429, None, Default::default()),
        AuthError::Http(501),
        AuthError::SessionChanged,
        AuthError::Cancelled,
        // Unclassified.
        AuthError::InvalidResponse,
    ] {
        assert!(!recoverable(&error), "{error:?}");
    }
}

#[test]
fn two_jittered_retries_then_throttled_probes() {
    let start = Instant::now();
    let mut c = Controller::new();
    assert!(c.start(start));
    assert!(!c.start(start), "one query at a time");
    let first = c.finish(Err(&AuthError::Unavailable), 0.0);
    assert_eq!(first, Next::RetryAfter(Duration::from_millis(750)));
    c.start(start + Duration::from_millis(750));
    let second = c.finish(
        Err(&AuthError::Response(503, None, Default::default())),
        0.999,
    );
    assert!(
        matches!(second, Next::RetryAfter(d) if d >= Duration::from_millis(2_990) && d < Duration::from_secs(3))
    );
    let at = start + Duration::from_secs(4);
    c.start(at);
    assert_eq!(c.finish(Err(&AuthError::Unavailable), 0.5), Next::Idle);
    // Focus right away: waits for the five-second spacing; probes coalesce.
    assert_eq!(
        c.probe(at + Duration::from_secs(1), true),
        Next::RetryAfter(Duration::from_secs(4))
    );
    assert_eq!(c.probe(at + Duration::from_secs(1), true), Next::Idle);
}

#[test]
fn denials_never_schedule_retries_or_probes() {
    let mut c = Controller::new();
    c.start(Instant::now());
    assert_eq!(c.finish(Err(&AuthError::Http(403)), 0.1), Next::Idle);
    assert_eq!(c.probe(Instant::now(), true), Next::Idle);
    c.start(Instant::now());
    assert_eq!(c.finish(Ok(()), 0.1), Next::Idle);
}

/// `defers hidden-window retries until visible`: the controller's part.
#[test]
fn a_hidden_window_skips_its_retry_and_probes_once_it_shows() {
    let start = Instant::now();
    let mut c = Controller::new();
    assert!(c.start(start));
    assert!(matches!(
        c.finish(Err(&AuthError::Unavailable), 0.0),
        Next::RetryAfter(_)
    ));
    assert!(!c.due(false), "the retry does not run while hidden");
    let later = start + Duration::from_secs(60);
    assert_eq!(c.probe(later, false), Next::Idle, "nor does a probe");
    assert_eq!(c.probe(later, true), Next::RetryAfter(Duration::ZERO));
    assert!(c.due(true));
}
