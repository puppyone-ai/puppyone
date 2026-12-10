//! A Markdown or CSV document's backlinks control: a quiet "N backlinks"
//! pill in the pane's bottom-right corner (the pane's status corner, clear
//! of the pane handle and the save and presence marks along the top),
//! opening a menu of the documents that link here, grouped by source. Each
//! entry names where the link sits (a line, a table row) over an excerpt
//! with the linking text emphasized; choosing one opens the source there
//! ([`EditorArea::open_backlink`]).
//!
//! The pill shows only what the index knows honestly: "Finding backlinks…"
//! before the project's first index, nothing when no document links here,
//! "No backlinks found" when some documents were not searched, and the
//! count otherwise (the menu then says when the search was partial). The
//! menu is a keyboard menu (arrows, Home/End, Enter, Escape back to the
//! pill), like the Explorer's.
use super::EditorArea;
use crate::{
    app::explorer::BacklinkState,
    file_bench::navigation::{Backlink, Location, backlinks::SourceFormat},
    localization::{Arg, t, tf},
    theme::{self, Theme},
    ui::{
        appearance::ActiveAppearance,
        components::{Button, ButtonVariant, FileIcon, Menu, MenuItem, PopoverMenu},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::Disableable as _,
    component::{Sizable as _, Size},
};
use std::rc::Rc;

/// The most entries the menu lists; the rest are counted.
pub(super) const MAX_LISTED: usize = 200;
const MENU_WIDTH: f32 = 380.;
const MENU_MAX_HEIGHT: f32 = 420.;

/// What the control shows for one document.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Shown {
    /// The project's first index is being built.
    Finding,
    /// No document links here, but some were not searched.
    NoneFound,
    /// The documents that link here (`truncated`: maybe more).
    Links {
        entries: Vec<Backlink>,
        truncated: bool,
    },
}

/// What the control shows for `path`, given its project's backlinks;
/// `None` hides it (no backlinks, or a document backlinks do not cover).
pub(super) fn shown(state: Option<&BacklinkState>, path: &str) -> Option<Shown> {
    SourceFormat::of(path)?;
    let state = state?;
    let Some(index) = &state.index else {
        return state.building.then_some(Shown::Finding);
    };
    let entries = index.backlinks(path);
    if entries.is_empty() {
        return index.truncated().then_some(Shown::NoneFound);
    }
    Some(Shown::Links {
        entries: entries.to_vec(),
        truncated: index.truncated(),
    })
}

/// Opens a chosen backlink.
pub(super) type OpenBacklink = Rc<dyn Fn(&Backlink, &mut Window, &mut App)>;
/// The menu opened or closed.
pub(super) type OpenChange = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// A source's file name and folder (`""` at the root).
fn name_and_folder(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((folder, name)) => (name, folder),
        None => (path, ""),
    }
}

/// Where in its source a backlink sits, as the menu says it.
fn place(location: &Location) -> String {
    match location {
        Location::Text { line, .. } => tf(
            "editor.backlinks.line",
            &[("line", Arg::Number(*line as i64))],
        ),
        Location::Cell { row, .. } => {
            tf("editor.backlinks.row", &[("row", Arg::Number(*row as i64))])
        }
    }
}

/// The debug selector of a backlink's menu row.
pub(super) fn row_selector(backlink: &Backlink) -> String {
    let at = match &backlink.location {
        Location::Text { line, .. } => format!("L{line}"),
        Location::Cell { row, column } => format!("R{row}C{column}"),
    };
    format!("backlink:{}:{at}", backlink.source)
}

/// The menu's rows: per source a header (its icon, name and folder), then
/// its links, each where it sits over its excerpt.
pub(super) fn fill(
    mut menu: Menu,
    entries: &[Backlink],
    truncated: bool,
    icon_theme: SharedString,
    palette: Theme,
    on_open: OpenBacklink,
) -> Menu {
    let mut source: Option<&str> = None;
    for (n, backlink) in entries.iter().take(MAX_LISTED).enumerate() {
        if source != Some(backlink.source.as_str()) {
            if source.is_some() {
                menu = menu.separator();
            }
            source = Some(&backlink.source);
            let (name, folder) = name_and_folder(&backlink.source);
            let mut header = MenuItem::new(SharedString::from(name.to_owned()))
                .id(SharedString::from(format!("backlink-source-{n}")))
                .fact(true)
                .icon_element(FileIcon::file(name.to_owned(), icon_theme.clone()).size_px(14.));
            if !folder.is_empty() {
                header = header.detail(SharedString::from(folder.to_owned()));
            }
            menu = menu.item(header);
        }
        let excerpt = &backlink.excerpt;
        let emphasis = HighlightStyle {
            color: Some(palette.text.into()),
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        };
        let text = StyledText::new(excerpt.text.clone()).with_highlights(
            (!excerpt.emphasis.is_empty()).then(|| (excerpt.emphasis.clone(), emphasis)),
        );
        let chosen = backlink.clone();
        let on_open = on_open.clone();
        menu = menu.item(
            MenuItem::new(SharedString::from(place(&backlink.location)))
                .id(SharedString::from(format!("backlink-{n}")))
                .selector(SharedString::from(row_selector(backlink)))
                .icon_element(div().size(px(theme::metric::MENU_ICON_SLOT)))
                .below(div().line_clamp(2).child(text))
                .on_click(move |window, cx| on_open(&chosen, window, cx)),
        );
    }
    let hidden = entries.len().saturating_sub(MAX_LISTED);
    if hidden > 0 || truncated {
        menu = menu.separator();
    }
    if hidden > 0 {
        menu = menu.item(
            MenuItem::new(tf(
                "editor.backlinks.more",
                &[("count", Arg::Number(hidden as i64))],
            ))
            .id("backlinks-more")
            .line(),
        );
    }
    if truncated {
        menu = menu.item(
            MenuItem::new(t("editor.backlinks.partial"))
                .id("backlinks-partial")
                .line(),
        );
    }
    menu
}

/// The pill (and, for links, its menu).
#[allow(clippy::too_many_arguments)]
pub(super) fn control(
    slot: u64,
    shown: Shown,
    open: bool,
    icon_theme: SharedString,
    palette: Theme,
    on_open_change: OpenChange,
    on_open: OpenBacklink,
) -> AnyElement {
    let pill = |button: Button| {
        button
            .variant(ButtonVariant::Quiet)
            .with_size(Size::Small)
            .icon("link-2")
            .bg(theme::alpha(palette.panel_raised, 0.94))
            .border_1()
            .border_color(palette.border_subtle)
            .rounded(px(theme::metric::TOOLBAR_ACTION_RADIUS))
    };
    let id = |name: &str| SharedString::from(format!("editor-backlinks-{name}-{slot}"));
    match shown {
        Shown::Finding | Shown::NoneFound => {
            let key = if shown == Shown::Finding {
                "editor.backlinks.finding"
            } else {
                "editor.backlinks.noneFound"
            };
            let selector = format!("editor-backlinks-status-{slot}");
            div()
                .id(id("status-shell"))
                .debug_selector(move || selector.clone())
                .role(Role::Status)
                .opacity(0.72)
                .child(
                    pill(Button::new(id("status")))
                        .label(t(key))
                        .when(shown == Shown::NoneFound, |b| {
                            b.tooltip(t("editor.backlinks.partial"))
                        })
                        .disabled(true),
                )
                .into_any_element()
        }
        Shown::Links { entries, truncated } => {
            let label = tf(
                "editor.backlinks.count",
                &[("count", Arg::Number(entries.len() as i64))],
            );
            let selector = format!("editor-backlinks-{slot}");
            let trigger = pill(Button::new(id("trigger")))
                .label(label)
                .accessibility_label(t("editor.backlinks.show"))
                .tooltip(t("editor.backlinks.show"));
            div()
                .debug_selector(move || selector.clone())
                .child(
                    PopoverMenu::new(id("menu"))
                        .anchor(Anchor::BottomRight)
                        .offset(px(6.))
                        .open(open)
                        .on_open_change(move |opened, window, cx| {
                            on_open_change(*opened, window, cx)
                        })
                        .trigger(trigger)
                        .menu(move |menu, _, _| {
                            fill(
                                menu.w(px(MENU_WIDTH))
                                    .max_h(px(MENU_MAX_HEIGHT))
                                    .keyboard_navigation(),
                                &entries,
                                truncated,
                                icon_theme,
                                palette,
                                on_open,
                            )
                        }),
                )
                .into_any_element()
        }
    }
}

impl EditorArea {
    /// The backlinks control over `slot`'s pane, when its document is a
    /// workspace Markdown or CSV document.
    pub(in crate::app) fn backlinks_control(&self, slot: u64, cx: &App) -> Option<AnyElement> {
        if self.file_mode {
            return None;
        }
        let files = self.docs.read(cx).slot(slot)?;
        let workspace = files.workspace.clone()?;
        let path = files.opened()?.1.to_string_lossy().replace('\\', "/");
        let state = self.explorer.read(cx).backlinks(&workspace);
        let shown = shown(state.as_ref(), &path)?;
        let weak = self.weak.clone();
        let toggle = self.weak.clone();
        let element = control(
            slot,
            shown,
            self.backlinks_open == Some(slot),
            self.preferences
                .read(cx)
                .state
                .file_icon_theme
                .clone()
                .into(),
            cx.palette(),
            Rc::new(move |opened, _, cx| {
                let _ = toggle.update(cx, |s, cx| {
                    s.backlinks_open = opened.then_some(slot);
                    cx.notify();
                });
            }),
            Rc::new(move |backlink, window, cx| {
                let backlink = backlink.clone();
                let _ = weak.update(cx, |s, cx| s.open_backlink(&backlink, window, cx));
            }),
        );
        Some(
            div()
                .absolute()
                .bottom(px(10.))
                .right(px(16.))
                .child(element)
                .into_any_element(),
        )
    }

    /// Open a backlink's source where it links.
    pub(super) fn open_backlink(
        &mut self,
        backlink: &Backlink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.backlinks_open = None;
        self.docs.update(cx, |d, _| {
            let wake = d.wake().clone();
            d.open_backlink(backlink.source.clone().into(), &backlink.location, &wake);
        });
        self.sync(window, cx);
        cx.emit(super::EditorEvent::Pump);
        cx.notify();
    }

    /// Hands each document's newly saved text to its project's backlinks.
    pub(super) fn note_saves(&mut self, cx: &mut Context<Self>) {
        if self.file_mode {
            return;
        }
        let mut saved = Vec::new();
        {
            let docs = self.docs.read(cx);
            for &slot in self.hosts.keys() {
                let Some(files) = docs.slot(slot) else {
                    continue;
                };
                let seen = self.saves_seen.get(&slot).copied();
                if seen == Some(files.saves) {
                    continue;
                }
                // A copy seen for the first time was read, not saved.
                if seen.is_some()
                    && let (Some(workspace), Some(document)) = (&files.workspace, &files.document)
                {
                    saved.push((
                        workspace.clone(),
                        document.relative.clone(),
                        document.text.clone(),
                    ));
                }
                self.saves_seen.insert(slot, files.saves);
            }
        }
        self.saves_seen
            .retain(|slot, _| self.hosts.contains_key(slot));
        if saved.is_empty() {
            return;
        }
        self.explorer.update(cx, |session, cx| {
            for (workspace, path, text) in saved {
                session.backlink_source_saved(&workspace, &path, &text, cx);
            }
        });
    }
}

#[cfg(test)]
mod component_tests {
    use super::*;
    use crate::file_bench::navigation::backlinks::Excerpt;
    use core::prelude::v1::test;
    use gpui_kit::test::TestWindowExt;
    use std::cell::RefCell;

    fn backlink(source: &str, location: Location, excerpt: &str, linked: &str) -> Backlink {
        let start = excerpt.find(linked).unwrap();
        Backlink {
            source: source.into(),
            location,
            excerpt: Excerpt {
                text: excerpt.into(),
                emphasis: start..start + linked.len(),
            },
            fragment: None,
        }
    }

    fn entries() -> Vec<Backlink> {
        vec![
            backlink(
                "notes/a.md",
                Location::Text {
                    line: 3,
                    range: 20..28,
                },
                "See [[Spec]] first.",
                "[[Spec]]",
            ),
            backlink(
                "notes/a.md",
                Location::Text {
                    line: 9,
                    range: 90..104,
                },
                "Then [the spec](Spec.md).",
                "[the spec](Spec.md)",
            ),
            backlink(
                "data/t.csv",
                Location::Cell { row: 4, column: 2 },
                "Alpha · [[Spec]] · 1",
                "[[Spec]]",
            ),
        ]
    }

    struct Harness {
        open: bool,
        shown: Shown,
        opened: Rc<RefCell<Vec<Backlink>>>,
    }
    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let weak = cx.weak_entity();
            let opened = self.opened.clone();
            let close = cx.weak_entity();
            div()
                .size_full()
                .flex()
                .items_end()
                .justify_end()
                .child(control(
                    7,
                    self.shown.clone(),
                    self.open,
                    "".into(),
                    cx.palette(),
                    Rc::new(move |open, _, cx| {
                        let _ = weak.update(cx, |h, cx| {
                            h.open = open;
                            cx.notify();
                        });
                    }),
                    Rc::new(move |backlink, _, cx| {
                        opened.borrow_mut().push(backlink.clone());
                        let _ = close.update(cx, |h, cx| {
                            h.open = false;
                            cx.notify();
                        });
                    }),
                ))
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
    }

    fn mount(
        cx: &mut TestAppContext,
        shown: Shown,
    ) -> (Rc<RefCell<Vec<Backlink>>>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::ui::components::bind_menu_keys(cx);
        });
        let opened = Rc::new(RefCell::new(Vec::new()));
        let sink = opened.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Harness {
            open: false,
            shown,
            opened: sink,
        });
        draw(cx);
        (opened, cx)
    }

    /// The pill opens a keyboard menu grouped by source; choosing an entry
    /// (by pointer or keys) asks to open that backlink, where it links.
    #[gpui::test]
    fn choosing_a_backlink_opens_its_source_at_the_link(cx: &mut TestAppContext) {
        let (opened, cx) = mount(
            cx,
            Shown::Links {
                entries: entries(),
                truncated: false,
            },
        );
        cx.update(|w, cx| w.click("editor-backlinks-trigger-7", cx));
        draw(cx);
        // Each source heads its links: the first link has the focus.
        cx.update(|w, _| {
            assert!(w.try_find("backlink-source-0").is_some());
            assert!(w.try_find("backlink-source-2").is_some());
            assert_eq!(w.find("backlink-0").focused(), Some(true));
        });
        cx.simulate_keystrokes("down");
        draw(cx);
        cx.update(|w, _| assert_eq!(w.find("backlink-1").focused(), Some(true)));
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert_eq!(*opened.borrow(), [entries()[1].clone()]);

        // A table's cell, by pointer.
        cx.update(|w, cx| w.click("editor-backlinks-trigger-7", cx));
        draw(cx);
        cx.update(|w, cx| w.click("backlink-2", cx));
        draw(cx);
        assert_eq!(opened.borrow().len(), 2);
        assert_eq!(
            opened.borrow()[1].location,
            Location::Cell { row: 4, column: 2 }
        );
        assert_eq!(opened.borrow()[1].source, "data/t.csv");
    }

    /// Before the first index, and when nothing was found in a partial
    /// search, the pill says so and opens nothing.
    #[gpui::test]
    fn the_pill_tells_an_unfinished_search(cx: &mut TestAppContext) {
        let (opened, cx) = mount(cx, Shown::Finding);
        cx.update(|w, cx| {
            assert!(w.try_find("editor-backlinks-status-7").is_some());
            w.click("editor-backlinks-status-7", cx);
        });
        draw(cx);
        assert!(opened.borrow().is_empty());
        cx.update(|w, _| assert!(w.try_find("backlink-0").is_none()));
    }

    #[test]
    fn what_the_pill_shows_follows_the_index() {
        use crate::file_bench::navigation::{
            BacklinkIndex, Document, FileStamp, ReferenceIndex,
            backlinks::{SourceCache, cached_source},
        };
        use std::sync::Arc;
        let mut sources = SourceCache::new();
        sources.insert(
            "a.md".into(),
            cached_source("a.md", "[[b]]\n", FileStamp::default(), None).unwrap(),
        );
        let index = Arc::new(ReferenceIndex::complete(
            ["a.md", "b.md", "c.md", "d.pdf"]
                .map(|p| Document {
                    path: p.into(),
                    name: p.into(),
                })
                .to_vec(),
        ));
        let built =
            |truncated| BacklinkIndex::resolve(Arc::new(sources.clone()), &index, truncated);
        let state = |index: Option<BacklinkIndex>, building| BacklinkState {
            index: index.map(Arc::new),
            building,
        };
        assert_eq!(
            shown(Some(&state(None, true)), "b.md"),
            Some(Shown::Finding)
        );
        assert_eq!(shown(Some(&state(None, false)), "b.md"), None);
        assert_eq!(shown(None, "b.md"), None);
        // Not a document backlinks cover.
        assert_eq!(
            shown(Some(&state(Some(built(false)), false)), "d.pdf"),
            None
        );
        assert!(matches!(
            shown(Some(&state(Some(built(false)), true)), "b.md"),
            Some(Shown::Links { entries, truncated: false }) if entries.len() == 1
        ));
        assert_eq!(shown(Some(&state(Some(built(false)), false)), "c.md"), None);
        assert_eq!(
            shown(Some(&state(Some(built(true)), false)), "c.md"),
            Some(Shown::NoneFound)
        );
        assert_eq!(row_selector(&entries()[2]), "backlink:data/t.csv:R4C2");
        assert_eq!(name_and_folder("notes/deep/a.md"), ("a.md", "notes/deep"));
        assert_eq!(name_and_folder("a.md"), ("a.md", ""));
    }
}
