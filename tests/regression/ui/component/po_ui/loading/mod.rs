use super::*;
use core::prelude::v1::test;

/// `CloudWorkspaceLoadingState`: a loader is neutral — the muted ink,
/// never the accent — unless its owner gives it another tone.
#[gpui::test]
fn a_loader_is_neutral_unless_given_a_tone(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        let t = cx.palette();
        assert!(matches!(LoadingMark::new("loading").tone, Tone::Neutral));
        assert_eq!(Tone::default().color(cx), t.muted);
        assert_ne!(Tone::Neutral.color(cx), t.accent);
        assert_eq!(Tone::Danger.color(cx), t.danger);
    });
}

struct Marks(fn() -> Vec<LoadingMark>);
impl Render for Marks {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().children((self.0)())
    }
}
/// What the window announces as loading: every status, by name.
fn statuses(cx: &mut gpui::TestAppContext, marks: fn() -> Vec<LoadingMark>) -> Vec<String> {
    use gpui_kit::test::TestQueryExt as _;
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Marks(marks));
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window
            .find_all_by_role(Role::Status)
            .iter()
            .map(|status| status.label().unwrap_or_default().to_owned())
            .collect()
    })
}

/// `LoadingMark`: `announces loading unless the host already does`.
#[gpui::test]
fn a_mark_announces_loading_unless_its_host_does(cx: &mut gpui::TestAppContext) {
    let names = statuses(cx, || {
        vec![
            LoadingMark::new("announced").label("Opening project"),
            LoadingMark::new("hidden").silent(),
        ]
    });
    assert_eq!(names, ["Opening project"]);
}

/// `what a loading mark is called`: once, by what its caller says.
#[gpui::test]
fn a_mark_is_announced_once_by_the_words_beside_it(cx: &mut gpui::TestAppContext) {
    assert_eq!(
        statuses(cx, || vec![LoadingMark::new("saving").beside("Saving")]),
        ["Saving"]
    );
}

/// `prefers the name it is given over its words`.
#[gpui::test]
fn a_given_name_wins_over_the_words(cx: &mut gpui::TestAppContext) {
    let names = statuses(cx, || {
        vec![
            LoadingMark::new("saving")
                .beside("Saving")
                .label("Saving the project"),
        ]
    });
    assert_eq!(names, ["Saving the project"]);
}

/// `falls back to the mark's localized name when an inline mark has no
/// words`.
#[gpui::test]
fn an_inline_mark_without_words_is_called_loading(cx: &mut gpui::TestAppContext) {
    assert_eq!(
        statuses(cx, || vec![LoadingMark::new("inline")]),
        ["Loading…"]
    );
}

/// `falls back to the mark's localized name when a page mark has no
/// words`.
#[gpui::test]
fn a_page_mark_without_words_is_called_loading(cx: &mut gpui::TestAppContext) {
    let names = statuses(cx, || {
        vec![LoadingMark::new("page").area().size(LoaderSize::Md)]
    });
    assert_eq!(names, ["Loading…"]);
}
