use super::*;
use core::prelude::v1::test;

#[test]
fn a_later_launch_hands_its_arguments_to_the_first() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = PathBuf::from("/tmp/somewhere");
    let Some(Instance::Primary(rx)) = acquire(dir.path(), &[], &cwd) else {
        panic!("the first launch holds the lock");
    };
    let args = vec![OsString::from("notes.md"), OsString::from("--flag")];
    assert!(matches!(
        acquire(dir.path(), &args, &cwd),
        Some(Instance::Forwarded)
    ));
    assert_eq!(rx.recv_blocking().unwrap(), (args, cwd));
}

#[test]
fn a_socket_left_behind_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    drop(UnixListener::bind(socket_path(dir.path())).unwrap());
    assert!(matches!(
        acquire(dir.path(), &[], Path::new("/")),
        Some(Instance::Primary(_))
    ));
}
