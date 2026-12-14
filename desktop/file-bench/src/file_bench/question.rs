//! A question a viewer puts to the person over its window, answered once:
//! the app shows it as its own dialog (`DesktopDialog`) when it has said how
//! (`set_asker`), else the system's prompt asks it.
use gpui::*;
use std::{cell::RefCell, rc::Rc};

pub struct Question {
    pub window: AnyWindowHandle,
    pub title: String,
    pub detail: String,
    /// The default answer's label (focused first; dismissing gives it).
    pub decline: String,
    pub accept: String,
    pub answer: Answer,
}

/// What the question does with the answer (`true`: accepted).
pub type Answer = Box<dyn FnOnce(bool, &mut App)>;

type Asker = Rc<dyn Fn(Question, &mut App)>;

thread_local! {
    static ASKER: RefCell<Option<Asker>> = const { RefCell::new(None) };
}

/// How the app shows questions over its windows.
pub fn set_asker(asker: impl Fn(Question, &mut App) + 'static) {
    ASKER.with(|a| *a.borrow_mut() = Some(Rc::new(asker)));
}

pub fn ask(question: Question, cx: &mut App) {
    if let Some(asker) = ASKER.with(|a| a.borrow().clone()) {
        asker(question, cx);
        return;
    }
    let Question {
        window,
        title,
        detail,
        decline,
        accept,
        answer,
    } = question;
    let asked = cx.update_window(window, |_, window, cx| {
        window.prompt(
            PromptLevel::Info,
            &title,
            Some(&detail),
            &[PromptButton::new(decline), PromptButton::new(accept)],
            cx,
        )
    });
    cx.spawn(async move |cx| {
        let accepted = match asked {
            Ok(reply) => matches!(reply.await, Ok(1)),
            Err(_) => false,
        };
        cx.update(|cx| answer(accepted, cx));
    })
    .detach();
}

/// "Open in default app" (`workspace:open-entry-external`): a file that may
/// run code asks first over `window`, and the path is checked again when
/// the answer comes (`open` refuses a link put there meanwhile).
pub fn open_external(
    window: Option<AnyWindowHandle>,
    path: std::path::PathBuf,
    failed: impl FnOnce(String, &mut App) + 'static,
    cx: &mut App,
) {
    use crate::localization::{t, tf};
    use crate::platform::desktop;
    // Failures are reported once the caller's update ends: a pane menu
    // command reports through the shell it is still updating.
    if !desktop::potentially_executable(&path) {
        if let Err(error) = desktop::open(&path) {
            cx.defer(move |cx| failed(error, cx));
        }
        return;
    }
    // A click asks over its own window; with none to ask over, nothing runs.
    let Some(window) = window.or_else(|| cx.active_window()) else {
        let error = t("native.executable.open.detail").to_owned();
        cx.defer(move |cx| failed(error, cx));
        return;
    };
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Asked once the caller's update ends: the dialog layer belongs to the
    // window's shell, which a pane menu command is still updating.
    let question = Question {
        window,
        title: t("native.executable.open.title").into(),
        detail: format!(
            "{} {}",
            tf(
                "native.executable.open.message",
                &[("fileName", name.into())]
            ),
            t("native.executable.open.detail")
        ),
        decline: t("native.executable.open.cancel").into(),
        accept: t("native.executable.open.confirm").into(),
        answer: Box::new(move |accepted, cx| {
            if accepted && let Err(error) = desktop::open(&path) {
                failed(error, cx);
            }
        }),
    };
    cx.defer(move |cx| ask(question, cx));
}

#[cfg(test)]
#[path = "../../../../tests/regression/editor/integration/po_file_bench/question.rs"]
mod integration_tests;
