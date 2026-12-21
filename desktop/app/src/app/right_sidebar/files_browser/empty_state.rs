//! Unified empty-folder onboarding state for the ADE View right-sidebar
//! [`FilesBrowser`], shared consistently across Icons (`Grid`), `List`, and
//! `Outline` (`Tree`) views.
//!
//! Uses the restrained menu-row grammar of IDE View's `editor_start.rs`:
//! one heading ("This folder is empty"), crisp `FileIcon` create rows, a 1px
//! hairline divider and an Upload/Import row (its arrow points up: files go
//! into this folder) with every label locked to the same vertical baseline,
//! plus full-pane Finder `ExternalPaths` drag-and-drop.
use super::FilesBrowser;
use crate::theme::visuals;
use crate::{
    features::create_new::Entry,
    localization::t as tr,
    theme::{self, Theme},
    ui::{
        appearance::ActiveAppearance as _,
        components::{FileIcon, Icon, Spinner},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::{
    base::{h_flex, v_flex},
    component::Sizable as _,
};
use std::path::PathBuf;

fn kind_selector(entry: Entry) -> &'static str {
    match entry {
        Entry::Markdown => "md",
        Entry::Csv => "csv",
        Entry::Html => "html",
        Entry::Whiteboard => "whiteboard",
        Entry::ContextMap => "context-map",
        Entry::Text => "txt",
        Entry::Json => "json",
        Entry::Slides => "slides",
        Entry::App => "app",
        Entry::Puppyflow => "puppyflow",
        Entry::Folder => "folder",
        Entry::CustomFiles => "custom",
    }
}

/// Concise, zero-fluff label matching the finalized empty-folder menu rows.
fn concise_entry_label(entry: Entry) -> &'static str {
    match entry {
        Entry::Markdown => "Markdown",
        Entry::Csv => "CSV",
        Entry::Html => "HTML",
        other => tr(other.label_key()),
    }
}

/// Single `30px` menu row with a fixed `18px` leading icon slot so every
/// label aligns on one crisp vertical baseline.
fn empty_menu_row(id: impl Into<ElementId>, selector: String, t: Theme) -> Stateful<Div> {
    h_flex()
        .id(id)
        .debug_selector(move || selector.clone())
        .w_full()
        .h(px(theme::control()))
        .px(px(visuals::spacing().normal))
        .gap(px(visuals::spacing().normal))
        .items_center()
        .rounded(px(visuals::corners().button))
        .text_size(px(theme::ty().ui.control))
        .line_height(px(theme::ty().left.line_height))
        .text_color(t.text)
        .cursor(theme::clickable_cursor())
        .hover(move |d| d.bg(t.hover))
}

fn icon_slot(icon: impl IntoElement) -> Div {
    div()
        .size(px(visuals::drawer().controls.label))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(icon)
}

impl FilesBrowser {
    /// Enabled file kinds from the user's `+ New` settings, followed by Folder.
    fn empty_create_entries(&self, cx: &App) -> Vec<Entry> {
        let prefs = &self.preferences.read(cx).state;
        let (main, _) = prefs
            .create_new
            .visible(prefs.experimental.puppy_flow_files);
        let mut entries: Vec<Entry> = main
            .into_iter()
            .filter(|e| !matches!(e, Entry::Folder | Entry::CustomFiles) && e.available())
            .collect();
        if Entry::Folder.available() {
            entries.push(Entry::Folder);
        }
        entries
    }

    /// Opens the native file picker and imports/uploads selected items into
    /// `target` via `Explorer::drop_external`.
    pub(super) fn prompt_import_files(&mut self, target: PathBuf, cx: &mut Context<Self>) {
        let hosted = self.host.read(cx).project.is_some();
        let prompt_title = tr(if hosted {
            "ade.files.uploadFiles"
        } else {
            "ade.files.importFiles"
        });
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some(prompt_title.into()),
        });
        let explorer = self.explorer.downgrade();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(paths))) = receiver.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = explorer.update(cx, |explorer, cx| {
                explorer.drop_external(&paths, &target, cx);
            });
        })
        .detach();
    }

    /// Unified empty-folder onboarding menu shared across Icons, List, and
    /// Outline views.
    pub(super) fn render_empty_state(&self, parent: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let drawer_metrics = visuals::drawer();
        let t = cx.palette();
        let m = theme::ty();
        let ty = m.ui;
        let hosted = self.host.read(cx).project.is_some();
        let caps = self.session.read(cx).capabilities();
        let can_create = caps.create || self.session.read(cx).can_queue_create();
        let takes_files = self.explorer.read(cx).takes_files(cx);
        let icon_theme: SharedString = self
            .preferences
            .read(cx)
            .state
            .file_icon_theme
            .clone()
            .into();

        // Read-only empty folder: quiet heading alone, no disabled buttons.
        if !can_create && !takes_files {
            return self.file_notice(
                div()
                    .id("ade-files-empty-readonly")
                    .debug_selector(|| "ade-files-empty-readonly".into())
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(visuals::spacing().outer))
                    .child(
                        v_flex()
                            .w(px(drawer_metrics.widths.empty_menu))
                            .max_w_full()
                            .mt(px(-visuals::spacing().footer))
                            .child(
                                div()
                                    .px(px(visuals::spacing().normal))
                                    .text_size(px(ty.control))
                                    .line_height(px(m.left.line_height))
                                    .text_color(t.subtle)
                                    .child(tr("ade.files.emptyFolder")),
                            ),
                    )
                    .into_any_element(),
            );
        }

        let create_entries = if can_create {
            self.empty_create_entries(cx)
        } else {
            Vec::new()
        };
        let creating_entry = self
            .session
            .read(cx)
            .creating()
            .filter(|(p, _)| *p == parent.as_path())
            .map(|(_, entry)| entry);
        let any_creating = creating_entry.is_some();
        let has_create_rows = !create_entries.is_empty();

        let create_rows: Vec<AnyElement> = create_entries
            .into_iter()
            .enumerate()
            .map(|(idx, entry)| {
                let target = parent.clone();
                let is_creating_this = creating_entry == Some(entry);
                let glyph: AnyElement = if entry == Entry::Folder {
                    FileIcon::folder(icon_theme.clone()).into_any_element()
                } else {
                    FileIcon::file(format!("x{}", entry.extension()), icon_theme.clone())
                        .into_any_element()
                };
                let kind_key = kind_selector(entry);
                let selector = format!("ade-files-empty-create:{kind_key}");
                empty_menu_row(("ade-files-empty-create", idx), selector, t)
                    .when(is_creating_this, |d| d.bg(t.hover))
                    .when(any_creating && !is_creating_this, |d| d.opacity(0.55))
                    .child(icon_slot(glyph))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(concise_entry_label(entry)),
                    )
                    .when(is_creating_this, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "ade-files-empty-creating".into())
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Spinner::new(
                                    SharedString::from(format!(
                                        "ade-files-empty-creating-{kind_key}"
                                    )),
                                    t.divider,
                                    t.muted,
                                )),
                        )
                    })
                    .when(!any_creating, |d| {
                        d.on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.explorer
                                .update(cx, |e, cx| e.emit_create(entry, target.clone(), cx));
                        }))
                    })
                    .into_any_element()
            })
            .collect();

        let upload_row = takes_files.then(|| {
            let target = parent.clone();
            let label = tr(if hosted {
                "ade.files.uploadFiles"
            } else {
                "ade.files.importFiles"
            });
            empty_menu_row(
                "ade-files-empty-upload",
                "ade-files-empty-upload".to_owned(),
                t,
            )
            .child(icon_slot(
                Icon::new("upload")
                    .small()
                    .stroke(drawer_metrics.lines.upload)
                    .color(t.muted),
            ))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .on_click(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                s.prompt_import_files(target.clone(), cx);
            }))
            .into_any_element()
        });

        let list = v_flex()
            .id("ade-files-empty-list")
            .debug_selector(|| "ade-files-empty-list".into())
            .w(px(drawer_metrics.widths.empty_menu))
            .max_w_full()
            .mt(px(-visuals::spacing().footer))
            .child(
                div()
                    .debug_selector(|| "ade-files-empty-heading".into())
                    .px(px(visuals::spacing().normal))
                    .pb(px(visuals::spacing().content))
                    .text_size(px(ty.control))
                    .line_height(px(m.left.line_height))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text)
                    .child(tr("ade.files.emptyFolder")),
            )
            .children(create_rows)
            .when(has_create_rows && takes_files, |d| {
                d.child(
                    div()
                        .mx(px(visuals::spacing().normal))
                        .my(px(visuals::spacing().inline))
                        .h(px(visuals::spacing().stroke))
                        .bg(t.divider),
                )
            })
            .children(upload_row)
            .when(takes_files, |d| {
                d.child(
                    div()
                        .id("ade-files-empty-drop-hint")
                        .debug_selector(|| "ade-files-empty-drop-hint".into())
                        .mt(px(visuals::spacing().section))
                        .px(px(visuals::spacing().normal))
                        .text_size(px(ty.meta))
                        .line_height(px(m.right.caption_line_height))
                        .text_color(t.subtle)
                        .child(tr("ade.files.dropHint")),
                )
            });

        let drop_target = parent.clone();
        let menu_parent = parent;
        let canvas = div()
            .id("ade-files-empty")
            .debug_selector(|| "ade-files-empty".into())
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(visuals::spacing().outer))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    let parent = menu_parent.clone();
                    s.explorer.update(cx, |explorer, cx| {
                        explorer.open_create_menu(
                            parent,
                            crate::app::explorer::MenuAt::Pointer(e.position),
                            cx,
                        );
                    });
                }),
            )
            .when(takes_files, |d| {
                d.drag_over::<ExternalPaths>(move |d, _, _, _| d.bg(t.hover))
                    .on_drop(cx.listener(move |s, paths: &ExternalPaths, _, cx| {
                        cx.stop_propagation();
                        s.explorer.update(cx, |e, cx| {
                            e.drop_external(paths.paths(), &drop_target, cx);
                        });
                    }))
            })
            .child(list);

        div()
            .relative()
            .size_full()
            .child(self.file_notice(canvas.into_any_element()))
            .child(self.explorer.read(cx).context_menu_host())
            .into_any_element()
    }
}
