use super::*;
use core::prelude::v1::test;

/// `workspace-files-ipc`: an executable asks before it opens, a link
/// swapped in while the question is open is refused, and a document
/// opens without asking.
#[gpui::test]
fn executables_ask_first_and_are_checked_again_after_the_answer(cx: &mut TestAppContext) {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("run.command");
    let note = dir.path().join("note.md");
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(&script, "echo safe").unwrap();
    std::fs::write(&note, "# note").unwrap();
    std::fs::write(outside.path().join("replacement.command"), "echo outside").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o644)).unwrap();
    let window = cx.add_window(|_, _| gpui::Empty).into();
    let opened = crate::platform::desktop::record_opens();
    let asked: Rc<RefCell<Vec<Question>>> = Rc::default();
    let questions = asked.clone();
    cx.update(|_| set_asker(move |question, _| questions.borrow_mut().push(question)));
    let failures: Rc<RefCell<Vec<String>>> = Rc::default();
    let open = |path: &std::path::Path, cx: &mut TestAppContext| {
        let failures = failures.clone();
        let path = path.to_path_buf();
        cx.update(|cx| {
            open_external(
                Some(window),
                path,
                move |e, _| failures.borrow_mut().push(e),
                cx,
            )
        });
    };

    open(&note, cx);
    assert!(asked.borrow().is_empty(), "a document opens without asking");
    assert_eq!(*opened.borrow(), std::slice::from_ref(&note));

    open(&script, cx);
    let question = asked.borrow_mut().pop().expect("an executable asks first");
    assert_eq!(question.title, "Open executable file?");
    assert!(question.detail.contains("run.command"));
    assert_eq!(
        (question.decline.as_str(), question.accept.as_str()),
        ("Cancel", "Open")
    );
    cx.update(|cx| (question.answer)(false, cx));
    assert_eq!(opened.borrow().len(), 1, "declining opens nothing");

    #[cfg(unix)]
    {
        open(&script, cx);
        let question = asked.borrow_mut().pop().unwrap();
        std::fs::remove_file(&script).unwrap();
        std::os::unix::fs::symlink(outside.path().join("replacement.command"), &script).unwrap();
        cx.update(|cx| (question.answer)(true, cx));
        assert_eq!(opened.borrow().len(), 1, "a link swapped in is not opened");
        assert_eq!(failures.borrow().len(), 1);
        std::fs::remove_file(&script).unwrap();
        std::fs::write(&script, "echo safe").unwrap();
    }
    open(&script, cx);
    let question = asked.borrow_mut().pop().unwrap();
    cx.update(|cx| (question.answer)(true, cx));
    assert_eq!(opened.borrow().last(), Some(&script));
}
