//! `HtmlViewer` (`viewers/html/HtmlViewer.tsx`): Interact (the page running
//! in the system web engine, relative assets from the document's folder,
//! the product's interaction CSS) and Source (the native code editor, which
//! owns the text, undo and saves). The pane menu's "HTML view mode"
//! segmented control switches between them; an empty page offers Source.
//!
//! Edit (`HtmlVisualSurface`, `html_visual`) flushes uncommitted block drafts
//! through the async `prepare` barrier (`VW-22`) before leaving `Mode::Edit`,
//! and shares normalized `viewportState` scroll progress (`VW-23`) with
//! Interact ([`html_interact`]).
pub mod interact;
pub mod page;
pub mod preview;
pub mod tools;
pub mod visual;

use self::{
    interact::{Access, Interact},
    tools::{HtmlToolAction, HtmlToolMode, HtmlToolSnapshot},
};
use super::{
    code,
    source_split::{DOCUMENT_EDITING_TOGGLE_ID, DOCUMENT_SOURCE_PANEL_TOGGLE_ID, SourceSplit},
    structured::theme_update_script,
};
#[cfg(any(test, feature = "dev-capture", feature = "test-support"))]
use crate::file_bench::registry::SurfaceTestProbe;
use crate::{
    file_bench::{
        navigation::ReferenceContext,
        registry::{
            HostCommand, HtmlWindowTools, PaneEntries, PaneItemId, PaneSegmentId, SurfaceEvents,
            SurfaceRequest, ViewerSurface, viewer_budget,
        },
        workbench::{
            find::FindEvent,
            pane::{Item, ItemKind, Segment, Segmented, Switch},
            view_state::SurfaceViewState,
        },
    },
    localization::t,
    theme,
    typography::Scale,
    ui::appearance::ActiveAppearance,
};
use gpui::{prelude::*, *};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

/// The pane menu's folder access toggle (`html-folder-access`).
const FOLDER_ACCESS: &str = "html-folder-access";
const SOURCE_PREVIEW_REFRESH_DELAY: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Preview,
    Edit,
    Source,
}

type FlushCallback = Box<dyn FnOnce(&mut Window, &mut App)>;

/// Edit's note that the page's scripts do not run there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ScriptsNote {
    #[default]
    Hidden,
    Shown,
    /// Closed: not shown again while the document is open.
    Dismissed,
}

pub fn open(request: &SurfaceRequest, window: &mut Window, cx: &mut App) -> Box<dyn ViewerSurface> {
    Box::new(surface(request, window, cx))
}

fn surface(request: &SurfaceRequest, window: &mut Window, cx: &mut App) -> HtmlSurface {
    let source: Rc<dyn ViewerSurface> = Rc::from(code::open_document(
        request,
        None,
        request.file_mode,
        window,
        cx,
    ));
    let scroll_ratio = Rc::new(Cell::new(0.0f32));
    let interact = Interact::new(request, source.clone(), scroll_ratio.clone(), window, cx);
    interact.refresh(cx);
    let empty = cx.new(|_| EmptyPage);
    let mode = Rc::new(Cell::new(Mode::Preview));
    let visual: Rc<RefCell<Option<visual::Session>>> = Rc::new(RefCell::new(None));
    let scripts_note: Rc<Cell<ScriptsNote>> = Rc::default();
    let source_panel = Rc::new(Cell::new(false));
    let split = request.file_mode.then(|| {
        let mode = mode.clone();
        let visual = visual.clone();
        let interact = interact.clone();
        let empty = empty.clone();
        let note = scripts_note.clone();
        let source = source.clone();
        let panel_open = source_panel.clone();
        cx.new(|cx| {
            SourceSplit::new(
                move || page_element(mode.get(), &visual, &interact, &empty, &note),
                move || panel_open.get().then(|| source.element()),
                cx,
            )
        })
    });
    let dark = Rc::new(Cell::new(request.dark));
    let name = Rc::new(RefCell::new(request.name.to_owned()));
    let read_only = Rc::new(Cell::new(false));
    {
        let mut actions = Vec::new();
        if let Some(path) = interact.local_file_path() {
            actions.push(super::web::WebFallbackAction::open_local_in_browser(path));
        }
        let mode_src = mode.clone();
        let split_weak = split.as_ref().map(|s| s.downgrade());
        let source_weak = Rc::downgrade(&source);
        actions.push(super::web::WebFallbackAction::view_source(
            move |window, cx| {
                mode_src.set(Mode::Source);
                if let Some(split) = split_weak.as_ref().and_then(|s| s.upgrade()) {
                    split.update(cx, |_, cx| cx.notify());
                }
                if let Some(source) = source_weak.upgrade()
                    && let Some(focus) = source.focus_handle(cx)
                {
                    focus.focus(window, cx);
                }
                window.refresh();
            },
        ));
        interact.set_fallback_actions(actions, cx);
    }
    {
        let window_handle = window.window_handle();
        let mode = mode.clone();
        let visual = visual.clone();
        let interact_ref = interact.clone();
        let source = source.clone();
        let split = split.clone();
        let dark = dark.clone();
        let name = name.clone();
        let read_only = read_only.clone();
        let scroll_ratio = scroll_ratio.clone();
        let scripts_note = scripts_note.clone();
        interact.set_on_edit(Rc::new(move |cx| {
            let lower = name.borrow().to_ascii_lowercase();
            if mode.get() != Mode::Preview
                || read_only.get()
                || !(lower.ends_with(".html") || lower.ends_with(".htm"))
                || source.composing(cx)
            {
                return;
            }
            let text = source.text(cx).unwrap_or_default();
            let doc_name = name.borrow().clone();
            if !visual::admits(&doc_name, &text) {
                return;
            }
            interact_ref.suspend(cx);
            let (mode, visual, interact_ref, source, split, dark, read_only, scroll_ratio) = (
                mode.clone(),
                visual.clone(),
                interact_ref.clone(),
                source.clone(),
                split.clone(),
                dark.clone(),
                read_only.clone(),
                scroll_ratio.clone(),
            );
            let scripts_note = scripts_note.clone();
            let _ = cx.update_window(window_handle, move |_, window, cx| {
                let unavailable: visual::Unavailable = {
                    let (mode, visual, interact, split) = (
                        mode.clone(),
                        visual.clone(),
                        interact_ref.clone(),
                        split.clone(),
                    );
                    Rc::new(move |window, cx| {
                        if mode.get() != Mode::Edit {
                            return;
                        }
                        interact.resume(cx);
                        mode.set(Mode::Preview);
                        *interact.notice.borrow_mut() = Some(t("editor.html.unsupported").into());
                        if let Some(split) = &split {
                            split.update(cx, |_, cx| cx.notify());
                        }
                        interact.redraw(cx);
                        let visual = visual.clone();
                        window.on_next_frame(move |_, _| drop(visual.borrow_mut().take()));
                        window.refresh();
                    })
                };
                let on_find: visual::FindCallback = {
                    let interact = interact_ref.clone();
                    Rc::new(move |current, total, cx| {
                        interact.emit_find_result(current, total, cx);
                    })
                };
                scripts_note.set(note_scripts(scripts_note.get(), &text));
                let session = visual::Session::start(
                    visual::Params {
                        text,
                        name: doc_name,
                        folder: interact_ref.folder(),
                        assets: interact_ref.assets(),
                        dark: dark.get(),
                        enabled: !read_only.get(),
                        budget: viewer_budget("html-artifact"),
                        initial_scroll: scroll_ratio.get(),
                    },
                    source,
                    scroll_ratio,
                    unavailable,
                    on_find,
                    window,
                    cx,
                );
                *visual.borrow_mut() = Some(session);
                mode.set(Mode::Edit);
                if let Some(split) = &split {
                    split.update(cx, |_, cx| cx.notify());
                }
                interact_ref.redraw(cx);
                window.refresh();
            });
        }));
    }
    HtmlSurface {
        source,
        interact,
        empty,
        mode,
        file_mode: request.file_mode,
        source_panel,
        split,
        refresh_task: Rc::default(),
        dark,
        name,
        read_only,
        scroll_ratio,
        visual,
        scripts_note,
    }
}

/// `isHtmlDocumentEmpty`: only a definitely empty document — nothing but a
/// doctype, the html/head/body shell, comments, a title, metadata and
/// whitespace. Scripts, styles, stylesheets and refreshes may produce
/// content, so such pages still run in the preview.
pub fn is_empty_page(text: &str) -> bool {
    let mut rest = text;
    let mut in_title = false;
    while !rest.is_empty() {
        let Some(open) = rest.find('<') else {
            return in_title || rest.trim().is_empty();
        };
        if !in_title && !rest[..open].trim().is_empty() {
            return false;
        }
        rest = &rest[open..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let Some(close) = tag_end(rest) else {
            // An unterminated tag is text to the parser.
            return in_title;
        };
        let tag = &rest[1..close];
        rest = &rest[close + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect::<String>()
            .to_ascii_lowercase();
        if in_title {
            if closing && name == "title" {
                in_title = false;
            }
            continue;
        }
        match name.as_str() {
            "" if tag.starts_with('!') => {}
            "html" | "head" | "body" | "base" => {}
            "title" => in_title = !closing,
            "meta" => {
                let refresh =
                    meta_http_equiv(tag).is_some_and(|value| value.eq_ignore_ascii_case("refresh"));
                if refresh {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// The index of the `>` that ends the tag `tag` opens, outside quotes.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    for (index, c) in tag.char_indices().skip(1) {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(index),
            _ => {}
        }
    }
    None
}

/// A `<meta>` tag's `http-equiv` value.
fn meta_http_equiv(tag: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find("http-equiv")?;
    let value = tag[at + "http-equiv".len()..]
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    Some(match value.chars().next()? {
        quote @ ('"' | '\'') => value[1..].split(quote).next()?.to_owned(),
        _ => value
            .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .next()?
            .to_owned(),
    })
}

/// Whether the page runs a script. Edit shows the page without them, so
/// what they draw is missing there; JSON and other data blocks never run.
fn runs_scripts(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("<script") {
        rest = &rest[at..];
        let named = rest[7..]
            .chars()
            .next()
            .is_none_or(|c| c.is_ascii_whitespace() || c == '>' || c == '/');
        let Some(close) = tag_end(rest) else {
            return named;
        };
        if named {
            let kind = attribute(&rest[7..close], "type").unwrap_or_default();
            let kind = kind.trim();
            if kind.is_empty()
                || kind == "module"
                || kind.contains("javascript")
                || kind.contains("ecmascript")
                || kind == "text/jscript"
                || kind == "text/livescript"
            {
                return true;
            }
        }
        rest = &rest[close + 1..];
    }
    false
}

/// The value of the attribute `name` in a tag's attribute text, outside
/// quotes; an attribute without a value is empty.
fn attribute(attributes: &str, name: &str) -> Option<String> {
    let mut rest = attributes;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(rest.len());
        let attribute = &rest[..end];
        rest = rest[end..].trim_start();
        let value = match rest.strip_prefix('=') {
            Some(value) => {
                let value = value.trim_start();
                let (value, after) = match value.chars().next() {
                    Some(quote @ ('"' | '\'')) => match value[1..].find(quote) {
                        Some(close) => (&value[1..close + 1], &value[close + 2..]),
                        None => (&value[1..], ""),
                    },
                    _ => {
                        let end = value
                            .find(|c: char| c.is_ascii_whitespace())
                            .unwrap_or(value.len());
                        (&value[..end], &value[end..])
                    }
                };
                rest = after;
                value
            }
            None => "",
        };
        if attribute == name {
            return Some(value.to_owned());
        }
    }
}

/// Edit's scripts note for `text`, unless the person closed it.
fn note_scripts(note: ScriptsNote, text: &str) -> ScriptsNote {
    match note {
        ScriptsNote::Dismissed => ScriptsNote::Dismissed,
        _ if runs_scripts(text) => ScriptsNote::Shown,
        _ => ScriptsNote::Hidden,
    }
}

fn page_element(
    mode: Mode,
    visual: &RefCell<Option<visual::Session>>,
    interact: &Interact,
    empty: &Entity<EmptyPage>,
    scripts_note: &Rc<Cell<ScriptsNote>>,
) -> AnyElement {
    use crate::ui::components::{FloatingNotice, NoticeTone};
    let body = match mode {
        Mode::Source => div().size_full().into_any_element(),
        Mode::Edit => match visual.borrow().as_ref() {
            Some(session) => session.frame.clone().into_any_element(),
            None => div().size_full().into_any_element(),
        },
        Mode::Preview if interact.is_empty.get() => empty.clone().into_any_element(),
        Mode::Preview => interact.element(),
    };
    let mut notices = Vec::new();
    if let Some(text) = interact.notice.borrow().clone() {
        let notice = interact.notice.clone();
        notices.push(
            FloatingNotice::new("html-editor-notice", text)
                .tone(NoticeTone::Danger)
                .on_dismiss(move |window, _| {
                    notice.borrow_mut().take();
                    window.refresh();
                }),
        );
    }
    if mode == Mode::Preview
        && let Some(unloaded) = interact.unloaded_notice()
    {
        notices.push(unloaded);
    }
    if mode == Mode::Edit && scripts_note.get() == ScriptsNote::Shown {
        let note = scripts_note.clone();
        notices.push(
            FloatingNotice::new("html-edit-scripts", t("native.html.editScripts"))
                .tone(NoticeTone::Info)
                .on_dismiss(move |window, _| {
                    note.set(ScriptsNote::Dismissed);
                    window.refresh();
                }),
        );
    }
    div()
        .size_full()
        .flex()
        .flex_col()
        .when(!notices.is_empty(), |d| {
            d.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(8.))
                    .children(notices),
            )
        })
        .child(div().flex_1().min_h_0().child(body))
        .into_any_element()
}

struct HtmlSurface {
    source: Rc<dyn ViewerSurface>,
    interact: Interact,
    empty: Entity<EmptyPage>,
    mode: Rc<Cell<Mode>>,
    file_mode: bool,
    source_panel: Rc<Cell<bool>>,
    split: Option<Entity<SourceSplit>>,
    refresh_task: Rc<RefCell<Option<Task<()>>>>,
    dark: Rc<Cell<bool>>,
    name: Rc<RefCell<String>>,
    read_only: Rc<Cell<bool>>,
    scroll_ratio: Rc<Cell<f32>>,
    /// The Edit page while Edit mode is shown.
    visual: Rc<RefCell<Option<visual::Session>>>,
    scripts_note: Rc<Cell<ScriptsNote>>,
}

impl Drop for HtmlSurface {
    fn drop(&mut self) {
        // The page callbacks hold the surface's parts: without them the
        // pages, the Edit session and the source view go with the surface.
        self.interact.retire();
        let session = self.visual.borrow_mut().take();
        drop(session);
    }
}

impl HtmlSurface {
    fn notify_split(&self, cx: &mut App) {
        if let Some(split) = &self.split {
            split.update(cx, |_, cx| cx.notify());
        }
    }

    fn set_source_panel(&self, open: bool, window: &mut Window, cx: &mut App) {
        if !self.file_mode || open == self.source_panel.get() {
            return;
        }
        self.interact.notice.borrow_mut().take();
        if !open {
            if self.source.composing(cx) {
                *self.interact.notice.borrow_mut() =
                    Some(t("editor.html.finishComposition").into());
                self.notify_split(cx);
                return;
            }
            self.refresh_task.borrow_mut().take();
            if self.mode.get() == Mode::Preview {
                self.interact.refresh(cx);
            }
        }
        self.source_panel.set(open);
        self.notify_split(cx);
        if open && let Some(focus) = self.source.focus_handle(cx) {
            focus.focus(window, cx);
        }
    }

    /// `canVisualEdit`: an editable HTML document.
    fn can_visual_edit(&self) -> bool {
        let lower = self.name.borrow().to_ascii_lowercase();
        !self.read_only.get() && (lower.ends_with(".html") || lower.ends_with(".htm"))
    }

    fn start_visual(&self, window: &mut Window, cx: &mut App) -> bool {
        let text = self.source.text(cx).unwrap_or_default();
        let name = self.name.borrow().clone();
        if !visual::admits(&name, &text) {
            *self.interact.notice.borrow_mut() = Some(t("editor.html.unsupported").into());
            self.notify_split(cx);
            return false;
        }
        self.interact.suspend(cx);
        self.scripts_note
            .set(note_scripts(self.scripts_note.get(), &text));
        let unavailable: visual::Unavailable = {
            let (mode, visual, interact, split) = (
                self.mode.clone(),
                self.visual.clone(),
                self.interact.clone(),
                self.split.clone(),
            );
            Rc::new(move |window, cx| {
                if mode.get() != Mode::Edit {
                    return;
                }
                interact.resume(cx);
                mode.set(Mode::Preview);
                *interact.notice.borrow_mut() = Some(t("editor.html.unsupported").into());
                if let Some(split) = &split {
                    split.update(cx, |_, cx| cx.notify());
                }
                interact.redraw(cx);
                let visual = visual.clone();
                window.on_next_frame(move |_, _| drop(visual.borrow_mut().take()));
                window.refresh();
            })
        };
        let on_find: visual::FindCallback = {
            let interact = self.interact.clone();
            Rc::new(move |current, total, cx| {
                interact.emit_find_result(current, total, cx);
            })
        };
        let session = visual::Session::start(
            visual::Params {
                text,
                name,
                folder: self.interact.folder(),
                assets: self.interact.assets(),
                dark: self.dark.get(),
                enabled: !self.read_only.get(),
                budget: viewer_budget("html-artifact"),
                initial_scroll: self.scroll_ratio.get(),
            },
            self.source.clone(),
            self.scroll_ratio.clone(),
            unavailable,
            on_find,
            window,
            cx,
        );
        *self.visual.borrow_mut() = Some(session);
        true
    }

    /// Flushes any uncommitted visual draft via `prepare` (`VW-22`) BEFORE
    /// tearing down `Session` and completing the transition to `next`.
    fn leave_edit_to(
        &self,
        next: Mode,
        after: Option<FlushCallback>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mode = self.mode.clone();
        let visual = self.visual.clone();
        let source = self.source.clone();
        let interact = self.interact.clone();
        let split = self.split.clone();

        let finish = move |window: &mut Window, cx: &mut App| {
            visual.borrow_mut().take();
            source.reveal_range(None, window, cx);
            if next == Mode::Preview {
                interact.resume(cx);
            }
            mode.set(next);
            if let Some(split) = &split {
                split.update(cx, |_, cx| cx.notify());
            }
            interact.redraw(cx);
            if next == Mode::Source
                && let Some(focus) = source.focus_handle(cx)
            {
                focus.focus(window, cx);
            }
            if let Some(after) = after {
                after(window, cx);
            }
        };

        let ready_session = self.visual.borrow().as_ref().is_some_and(|s| s.is_ready());
        if ready_session {
            if let Some(session) = self.visual.borrow().as_ref() {
                session.prepare(window, cx, finish);
            }
        } else {
            finish(window, cx);
        }
    }

    #[cfg(test)]
    fn scroll_ratio(&self) -> f32 {
        self.scroll_ratio.get()
    }
}

impl ViewerSurface for HtmlSurface {
    fn uses_native_child_view(&self, _cx: &App) -> bool {
        self.mode.get() != Mode::Source && !self.interact.is_empty.get()
    }

    fn set_reference_context(&self, context: Option<ReferenceContext>, cx: &mut App) {
        self.interact.set_references(context.clone());
        self.source.set_reference_context(context, cx);
    }

    fn element(&self) -> AnyElement {
        if let Some(split) = &self.split {
            return split.clone().into_any_element();
        }
        if self.mode.get() == Mode::Source {
            return self.source.element();
        }
        page_element(
            self.mode.get(),
            &self.visual,
            &self.interact,
            &self.empty,
            &self.scripts_note,
        )
    }

    fn subscribe(&self, events: SurfaceEvents, cx: &mut App) -> Option<Subscription> {
        let split_for_interact = self.split.clone();
        let events_for_interact = events.clone();
        self.interact.set_events(Rc::new(move |event, cx| {
            if matches!(event, crate::file_bench::registry::SurfaceEvent::Redraw)
                && let Some(split) = &split_for_interact
            {
                split.update(cx, |_, cx| cx.notify());
            }
            events_for_interact(event, cx);
        }));
        let (visual, source, interact, mode, source_panel, refresh_task, file_mode) = (
            self.visual.clone(),
            self.source.clone(),
            self.interact.clone(),
            self.mode.clone(),
            self.source_panel.clone(),
            self.refresh_task.clone(),
            self.file_mode,
        );
        let forward: SurfaceEvents = Rc::new(move |event, cx| {
            if matches!(event, crate::file_bench::registry::SurfaceEvent::Changed) {
                if let Some(text) = source.text(cx)
                    && let Some(session) = visual.borrow().as_ref()
                {
                    session.sync(&text, cx);
                }
                if file_mode && source_panel.get() && mode.get() == Mode::Preview {
                    let interact_for_task = interact.clone();
                    let task = interact.frame.update(cx, |_, cx| {
                        cx.spawn(async move |_, cx| {
                            cx.background_executor()
                                .timer(SOURCE_PREVIEW_REFRESH_DELAY)
                                .await;
                            cx.update(|cx| interact_for_task.refresh(cx));
                        })
                    });
                    *refresh_task.borrow_mut() = Some(task);
                }
            }
            events(event, cx)
        });
        self.source.subscribe(forward, cx)
    }

    fn text(&self, cx: &App) -> Option<String> {
        self.source.text(cx)
    }

    fn composing(&self, cx: &App) -> bool {
        self.source.composing(cx)
            || self
                .visual
                .borrow()
                .as_ref()
                .is_some_and(|s| s.has_pending_prepare())
    }

    fn replace_text(&self, text: &str, window: &mut Window, cx: &mut App) {
        self.source.replace_text(text, window, cx);
        match self.mode.get() {
            Mode::Preview => self.interact.refresh(cx),
            Mode::Edit => {
                let text = self.source.text(cx).unwrap_or_default();
                if let Some(session) = self.visual.borrow().as_ref() {
                    session.sync(&text, cx);
                }
            }
            Mode::Source => {}
        }
    }

    fn rebind_name(&self, name: &str, cx: &mut App) {
        *self.name.borrow_mut() = name.to_owned();
        self.source.rebind_name(name, cx);
        self.interact.rename(name, cx);
    }

    fn undo(&self, redo: bool, window: &mut Window, cx: &mut App) {
        if self.file_mode
            && self.source_panel.get()
            && self
                .source
                .focus_handle(cx)
                .is_some_and(|h| h.is_focused(window))
        {
            self.source.undo(redo, window, cx);
            return;
        }
        match self.mode.get() {
            Mode::Source => self.source.undo(redo, window, cx),
            Mode::Edit => {
                if let Some(session) = self.visual.borrow().as_ref() {
                    session.history(redo, &*self.source, window, cx);
                }
            }
            Mode::Preview => {
                if self.file_mode && self.source_panel.get() {
                    self.source.undo(redo, window, cx);
                }
            }
        }
    }

    fn apply(&self, read_only: bool, dark: bool, scale: Scale, window: &mut Window, cx: &mut App) {
        self.source.apply(read_only, dark, scale, window, cx);
        self.read_only.set(read_only);
        self.interact.set_dark(dark);
        let restyle = self.dark.replace(dark) != dark;
        if self.mode.get() == Mode::Edit {
            if read_only {
                // Flush any pending visual draft before leaving Edit for Interact.
                self.leave_edit_to(Mode::Preview, None, window, cx);
            } else if restyle {
                if let Some(session) = self.visual.borrow().as_ref() {
                    let script = theme_update_script(dark);
                    session.frame.update(cx, |f, _| {
                        f.apply_theme_in_place(dark, &script, None);
                    });
                }
                self.notify_split(cx);
            } else if let Some(session) = self.visual.borrow().as_ref() {
                session.set_enabled(true, cx);
            }
        }
    }

    fn view_state(&self, cx: &App) -> Option<SurfaceViewState> {
        let mut base = self.source.view_state(cx).unwrap_or_default();
        let mode = match self.mode.get() {
            Mode::Preview => "preview",
            Mode::Edit => "edit",
            Mode::Source => "source",
        };
        base.mode = Some(mode.to_owned());
        if self.mode.get() != Mode::Source {
            base.scroll_y = self.scroll_ratio.get().clamp(0.0, 1.0);
        }
        Some(base)
    }

    fn restore_view_state(&self, state: &SurfaceViewState, window: &mut Window, cx: &mut App) {
        self.source.restore_view_state(state, window, cx);
        match state.mode.as_deref() {
            Some("source") => {
                self.pane_segment(PaneSegmentId::Source, window, cx);
            }
            Some("edit") => {
                let ratio = state.scroll_y.clamp(0.0, 1.0);
                self.scroll_ratio.set(ratio);
                self.pane_segment(PaneSegmentId::Edit, window, cx);
            }
            _ => {
                let ratio = state.scroll_y.clamp(0.0, 1.0);
                if (ratio - self.scroll_ratio.get()).abs() > f32::EPSILON {
                    self.scroll_ratio.set(ratio);
                    self.interact.refresh(cx);
                }
                if self.mode.get() != Mode::Preview {
                    self.pane_segment(PaneSegmentId::Preview, window, cx);
                }
            }
        }
    }

    fn command(&self, cmd: HostCommand, window: &mut Window, cx: &mut App) {
        match cmd {
            // A new load, as Retry is: fresh read budgets and nothing
            // reported about the page it replaces.
            HostCommand::HtmlReload => self.interact.refresh(cx),
            HostCommand::Prepare => {
                if let Some(session) = self.visual.borrow().as_ref() {
                    session.prepare(window, cx, |_, _| {});
                }
            }
            HostCommand::Source if self.file_mode => {
                self.set_source_panel(!self.source_panel.get(), window, cx);
            }
            other => {
                self.source.command(other, window, cx);
            }
        }
    }

    fn focus_handle(&self, cx: &App) -> Option<FocusHandle> {
        if self.mode.get() == Mode::Source || (self.file_mode && self.source_panel.get()) {
            return self.source.focus_handle(cx);
        }
        None
    }

    fn pane(&self, cx: &App) -> PaneEntries {
        let access = self.interact.access();
        let mut items = Vec::new();
        if !matches!(access, Access::None | Access::Checking) {
            items.push(Item {
                id: FOLDER_ACCESS,
                label: t("editor.html.folderAccessToggle").into(),
                kind: ItemKind::Toggle(access == Access::Allowed),
            });
        }
        if self.file_mode {
            let mut toggles = Vec::new();
            if self.can_visual_edit() {
                toggles.push(Switch {
                    id: DOCUMENT_EDITING_TOGGLE_ID,
                    icon: "pencil",
                    label: t("editor.controls.edit").into(),
                    checked: self.mode.get() == Mode::Edit,
                });
            }
            toggles.push(Switch {
                id: DOCUMENT_SOURCE_PANEL_TOGGLE_ID,
                icon: "editor-mode-source",
                label: t("editor.controls.source").into(),
                checked: self.source_panel.get(),
            });
            return PaneEntries {
                segmented: None,
                toggles,
                items,
                find: true,
            };
        }
        let mut entries = match self.mode.get() {
            Mode::Source => self.source.pane(cx),
            Mode::Preview | Mode::Edit => PaneEntries {
                find: true,
                ..Default::default()
            },
        };
        let mut options = vec![Segment {
            id: "preview",
            icon: "mouse-pointer-2",
            label: t("editor.html.interact").into(),
        }];
        if self.can_visual_edit() {
            options.push(Segment {
                id: "edit",
                icon: "pencil",
                label: t("editor.html.edit").into(),
            });
        }
        options.push(Segment {
            id: "source",
            icon: "editor-mode-source",
            label: t("editor.mode.source").into(),
        });
        entries.segmented = Some(Segmented {
            label: t("editor.html.mode").into(),
            options,
            value: match self.mode.get() {
                Mode::Preview => "preview",
                Mode::Edit => "edit",
                Mode::Source => "source",
            },
        });
        entries.items.extend(items);
        entries
    }

    fn pane_segment(&self, segment: PaneSegmentId, window: &mut Window, cx: &mut App) {
        let next = match segment {
            PaneSegmentId::Source => Mode::Source,
            PaneSegmentId::Edit => Mode::Edit,
            _ => Mode::Preview,
        };
        if next == self.mode.get() || next == Mode::Edit && !self.can_visual_edit() {
            return;
        }
        self.interact.notice.borrow_mut().take();
        if self.source.composing(cx) {
            *self.interact.notice.borrow_mut() = Some(t("editor.html.finishComposition").into());
            self.notify_split(cx);
            return;
        }
        if self.mode.get() == Mode::Edit {
            self.leave_edit_to(next, None, window, cx);
            return;
        }
        if next == Mode::Edit {
            self.interact.set_tool_mode(HtmlToolMode::None, cx);
            if !self.start_visual(window, cx) {
                return;
            }
        } else if next == Mode::Source && self.mode.get() == Mode::Preview {
            self.interact.suspend(cx);
        }
        if next == Mode::Preview {
            self.interact.resume(cx);
        }
        self.mode.set(next);
        self.notify_split(cx);
        if next == Mode::Source
            && let Some(focus) = self.source.focus_handle(cx)
        {
            focus.focus(window, cx);
        }
    }

    fn pane_item(&self, item: PaneItemId, window: &mut Window, cx: &mut App) {
        match item {
            PaneItemId::HtmlFolderAccess => {
                let allowed = self.interact.access() == Access::Allowed;
                self.interact.set_allowed(!allowed, cx);
            }
            PaneItemId::DocumentEditing => {
                let next = if self.mode.get() == Mode::Edit {
                    PaneSegmentId::Preview
                } else {
                    PaneSegmentId::Edit
                };
                self.pane_segment(next, window, cx);
            }
            PaneItemId::DocumentSourcePanel => {
                self.set_source_panel(!self.source_panel.get(), window, cx);
            }
            other => self.source.pane_item(other, window, cx),
        }
    }

    fn find(&self, event: FindEvent, window: &mut Window, cx: &mut App) -> Option<(usize, usize)> {
        if self.mode.get() == Mode::Source
            || (self.file_mode
                && self.source_panel.get()
                && self
                    .source
                    .focus_handle(cx)
                    .is_some_and(|h| h.is_focused(window)))
        {
            return self.source.find(event, window, cx);
        }
        match self.mode.get() {
            Mode::Edit => self
                .visual
                .borrow()
                .as_ref()
                .and_then(|session| session.frame.read(cx).find(event, cx)),
            Mode::Preview => self.interact.frame.read(cx).find(event, cx),
            Mode::Source => self.source.find(event, window, cx),
        }
    }

    fn set_reading_style(&self, style: crate::file_bench::registry::ReadingStyle, cx: &mut App) {
        self.source.set_reading_style(style, cx);
    }

    fn as_html_tools(&self) -> Option<&dyn HtmlWindowTools> {
        Some(self)
    }

    #[cfg(any(test, feature = "dev-capture", feature = "test-support"))]
    fn as_test_probe(&self) -> Option<&dyn SurfaceTestProbe> {
        Some(self)
    }
}

impl HtmlWindowTools for HtmlSurface {
    fn html_tool_state(&self) -> Option<HtmlToolSnapshot> {
        self.file_mode.then(|| {
            self.interact
                .tool_snapshot(self.mode.get() == Mode::Edit, self.source_panel.get())
        })
    }

    fn set_html_tool(&self, mode: HtmlToolMode, window: &mut Window, cx: &mut App) {
        if !self.file_mode {
            return;
        }
        if mode != HtmlToolMode::None && self.mode.get() == Mode::Edit {
            let interact = self.interact.clone();
            self.leave_edit_to(
                Mode::Preview,
                Some(Box::new(move |_, cx| interact.set_tool_mode(mode, cx))),
                window,
                cx,
            );
            return;
        }
        self.interact.set_tool_mode(mode, cx);
    }

    fn trigger_html_action(&self, action: HtmlToolAction, window: &mut Window, cx: &mut App) {
        if !self.file_mode {
            return;
        }
        if matches!(
            action,
            HtmlToolAction::ReloadAndReset | HtmlToolAction::CaptureFullPage
        ) && self.mode.get() == Mode::Edit
        {
            let interact = self.interact.clone();
            self.leave_edit_to(
                Mode::Preview,
                Some(Box::new(move |_, cx| {
                    interact.trigger_tool_action(action, cx)
                })),
                window,
                cx,
            );
            return;
        }
        self.interact.trigger_tool_action(action, cx);
    }
}

#[cfg(any(test, feature = "dev-capture", feature = "test-support"))]
impl SurfaceTestProbe for HtmlSurface {
    #[cfg(test)]
    fn html_visual_deliver(&self, body: &str) -> bool {
        self.visual
            .borrow()
            .as_ref()
            .is_some_and(|s| s.deliver(body))
    }

    #[cfg(any(test, feature = "test-support"))]
    fn html_page_deliver(&self, body: &str, cx: &mut App) -> Option<SharedString> {
        self.interact.deliver(body, cx);
        self.interact.notice()
    }

    #[cfg(test)]
    fn code_editor(&self) -> Option<Entity<code::CodeView>> {
        self.source.as_test_probe()?.code_editor()
    }

    #[cfg(test)]
    fn page_entry(&self, cx: &App) -> Option<String> {
        self.interact.current_entry_html(cx)
    }
}

/// `HtmlDocumentEmpty`: an actionable empty page instead of a blank frame.
struct EmptyPage;
impl Render for EmptyPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .p(px(24.))
            .bg(p.canvas)
            .child(
                div()
                    .text_size(px(theme::ty().ui.body))
                    .text_color(p.text)
                    .child(t("editor.html.emptyTitle")),
            )
            .child(
                div()
                    .text_size(px(theme::ty().ui.meta))
                    .text_color(p.subtle)
                    .child(t("editor.html.emptyDescription")),
            )
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/component/po_file_bench/viewers/html/mod.rs"]
mod component_tests;

#[cfg(test)]
#[path = "../../../../../../tests/regression/editor/integration/po_file_bench/viewers/html/mod.rs"]
mod integration_tests;
