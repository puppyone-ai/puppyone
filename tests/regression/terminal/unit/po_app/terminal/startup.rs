use super::*;
#[test]
fn prompts_stay_covered_until_split_tui_sequences_or_384_utf16_units() {
    for sequence in READY {
        for split in 0..sequence.len() {
            let mut startup = Startup::agent();
            startup.observe(sequence.as_bytes());
            assert!(startup.covered());
            assert_eq!(startup.begin(), Some(Duration::from_millis(2400)));
            assert_eq!(startup.begin(), None);
            startup.observe(b"shell prompt and echoed command");
            assert!(startup.covered());
            startup.observe(&sequence.as_bytes()[..split]);
            assert!(startup.covered());
            startup.observe(&sequence.as_bytes()[split..]);
            assert!(!startup.covered());
        }
    }
    let mut startup = Startup::agent();
    startup.begin();
    startup.observe("x".repeat(383).as_bytes());
    assert!(startup.covered());
    startup.observe(&[0xe4, 0xb8]);
    assert!(
        startup.covered(),
        "partial UTF-8 is not a replacement character yet"
    );
    startup.observe(&[0xad]);
    assert!(!startup.covered());
    let mut startup = Startup::agent();
    startup.begin();
    startup.observe("😀".repeat(191).as_bytes());
    assert!(startup.covered());
    startup.observe("😀".as_bytes());
    assert!(!startup.covered(), "JavaScript counts UTF-16 units");
}
#[test]
fn timeout_is_bounded_begins_once_and_exit_or_failure_settles_pending_work() {
    for (input, expected) in [
        (f64::NAN, 2400),
        (f64::INFINITY, 2400),
        (-1., 0),
        (0., 0),
        (1.5, 2),
        (99_999., 5000),
    ] {
        let mut startup = Startup::pending(input);
        assert_eq!(
            startup.begin(),
            (expected > 0).then(|| Duration::from_millis(expected))
        );
        assert_eq!(startup.begin(), None);
        startup.settle();
        startup.settle();
        startup.observe(b"late output");
        assert!(!startup.covered());
        assert!(startup.text.is_empty());
        assert!(startup.utf8_tail.is_empty());
    }
    let mut startup = Startup::agent();
    startup.settle();
    assert_eq!(startup.begin(), None);
}
