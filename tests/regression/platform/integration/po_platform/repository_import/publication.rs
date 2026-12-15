use super::*;
use std::sync::{Barrier, mpsc};
#[test]
fn cancellation_and_real_directory_publication_have_one_winner() {
    for _ in 0..32 {
        let directory = tempfile::tempdir().unwrap();
        let staging = directory.path().join("staging");
        let destination = directory.path().join("published");
        std::fs::create_dir(&staging).unwrap();
        std::fs::write(staging.join("note.md"), "complete").unwrap();
        let (control, _events) = Publication::new(Arc::new(AtomicBool::new(false)));
        let control = Arc::new(control);
        let barrier = Arc::new(Barrier::new(3));
        let (answered, answer) = mpsc::channel();
        let cancel = {
            let control = control.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let accepted = control.cancel();
                let _ = answered.send(accepted);
                accepted
            })
        };
        let publish = {
            let control = control.clone();
            let barrier = barrier.clone();
            let staging = staging.clone();
            let destination = destination.clone();
            std::thread::spawn(move || {
                barrier.wait();
                control.commit(|| {
                    // Keep the publication boundary owned until the competing
                    // cancellation responds, without a timing assumption.
                    assert!(
                        !answer
                            .recv_timeout(std::time::Duration::from_secs(5))
                            .unwrap()
                    );
                    crate::platform::templates::publish(&staging, &destination)
                        .map_err(|e| e.to_string())
                })
            })
        };
        barrier.wait();
        let cancelled = cancel.join().unwrap();
        let result = publish.join().unwrap();
        if cancelled {
            assert!(result.is_err());
            assert!(!destination.exists());
            assert!(staging.join("note.md").exists());
        } else {
            result.unwrap();
            assert!(!staging.exists());
            assert_eq!(
                std::fs::read_to_string(destination.join("note.md")).unwrap(),
                "complete"
            );
        }
        assert!(!control.publishing());
    }
}
#[test]
fn publication_errors_restore_cancellation_and_precancellation_never_runs_the_operation() {
    let (control, events) = Publication::new(Arc::new(AtomicBool::new(false)));
    assert_eq!(
        control.commit::<()>(|| Err("destination occupied".into())),
        Err("destination occupied".into())
    );
    assert!(!control.publishing());
    assert!(events.try_recv().is_ok());
    assert!(control.cancel());
    assert!(
        control
            .commit::<()>(|| panic!("retired publication ran twice"))
            .is_err()
    );
    let cancelled = Arc::new(AtomicBool::new(true));
    let (control, _) = Publication::new(cancelled);
    assert!(
        control
            .commit::<()>(|| panic!("pre-cancelled publication ran"))
            .is_err()
    );
}
