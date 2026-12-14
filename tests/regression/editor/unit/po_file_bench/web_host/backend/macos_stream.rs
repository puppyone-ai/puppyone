use super::*;

/// The render service's hosts are dropped with its thread-local storage
/// when the app quits, after this registry may already be gone. Storage
/// registered first is destroyed last, so `LATE` drops its owner after
/// the registry; touching the destroyed registry would abort the process.
#[test]
fn an_owner_dropped_after_the_registry_is_gone_does_not_abort() {
    struct Late(u64);
    impl Drop for Late {
        fn drop(&mut self) {
            forget(self.0);
        }
    }
    thread_local! {
        static LATE: RefCell<Option<Late>> = const { RefCell::new(None) };
    }
    std::thread::spawn(|| {
        LATE.with(|late| *late.borrow_mut() = Some(Late(7)));
        OWNERS.with(|owners| owners.borrow_mut().insert(7, Weak::new()));
        assert!(OWNERS.with(|owners| owners.borrow().contains_key(&7)));
    })
    .join()
    .expect("the thread exits cleanly");
    // While the registry lives, forgetting removes the owner.
    OWNERS.with(|owners| owners.borrow_mut().insert(8, Weak::new()));
    forget(8);
    assert!(!OWNERS.with(|owners| owners.borrow().contains_key(&8)));
}
