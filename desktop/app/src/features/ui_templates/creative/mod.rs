//! Creative Mode owns only app-created drafts. Official windows consume validated
//! colour values and compiled builtins; native edits still need an explicit grant.
use super::{Preferences, TemplateStore};
use crate::features::sub_theme_catalog::style_id;
use draft::{Saved, Swatches};
use std::collections::BTreeMap;

mod board;
mod chat;
mod draft;
pub(super) use board::Sample;
pub(crate) use board::first_frame;
#[cfg(test)]
#[path = "../../../../../../tests/regression/ui/integration/po_app/ui_templates/creative.rs"]
mod integration_tests;

#[derive(Default)]
pub(super) struct Library {
    saved: BTreeMap<String, Saved>,
    pub(super) preview: Option<Preview>,
    counter: u64,
}

pub(super) struct Preview {
    pub(super) owner: gpui::EntityId,
    pub(super) style: String,
    pub(super) base: String,
    pub(super) family: po_theme::Family,
}

fn family(
    id: String,
    name: String,
    parent: Option<&po_theme::Family>,
    colors: Swatches,
) -> po_theme::Family {
    let themes = [false, true]
        .into_iter()
        .map(|dark| {
            let mode = po_theme::Appearance::from_dark(dark);
            let edits =
                po_ui_templates::theme::swatches(colors.0[dark as usize]).into_entry(mode, |c| {
                    po_theme::Color {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                        a: c.a,
                    }
                });
            let Some(mut entry) = parent.and_then(|p| p.theme(mode)).cloned() else {
                return edits;
            };
            for (idx, value) in edits.style {
                if let Some((_, old)) = entry.style.iter_mut().find(|(key, _)| *key == idx) {
                    *old = value
                } else {
                    entry.style.push((idx, value))
                }
            }
            entry
        })
        .collect();
    po_theme::Family {
        id,
        name,
        author: None,
        themes,
    }
}

impl TemplateStore {
    pub(super) fn keep_creative(&mut self, item: Saved) {
        if !item.id.starts_with("creative-") || !Self::bundled_ids().any(|v| v == item.base) {
            return;
        }
        let Some(mut installed) = self.catalog.bundles.get(&item.base).cloned() else {
            return;
        };
        installed.family = Some(family(
            style_id(&item.id),
            item.name.clone(),
            installed.family.as_ref(),
            item.colors,
        ));
        installed.themed = true;
        if let Some(views) = self.catalog.packages.get(&item.base).cloned() {
            self.catalog.packages.insert(item.id.clone(), views);
        }
        self.sources.insert(item.id.clone());
        self.catalog.bundles.insert(item.id.clone(), installed);
        self.creative.saved.insert(item.id.clone(), item);
    }
    pub(crate) fn creative_name(&self, id: &str) -> Option<&str> {
        self.creative.saved.get(id).map(|s| s.name.as_str())
    }
    // Only the active editor may withdraw its overlay. A delayed teardown
    // must not discard a replacement editor's preview.
    fn clear_preview(&mut self, owner: gpui::EntityId, cx: &mut gpui::Context<Self>) {
        if self
            .creative
            .preview
            .as_ref()
            .is_some_and(|p| p.owner == owner)
        {
            self.creative.preview = None;
            self.register_themes();
            cx.notify();
        }
    }

    fn preview_colors(
        &mut self,
        owner: gpui::EntityId,
        style: &str,
        draft: &draft::Draft,
        colors: Swatches,
        cx: &mut gpui::Context<Self>,
    ) {
        if colors == Swatches::default() && style == draft.style_key() {
            self.clear_preview(owner, cx);
            return;
        }
        self.creative.counter = self.creative.counter.wrapping_add(1);
        self.creative.preview = Some(Preview {
            owner,
            style: style.to_owned(),
            base: draft.style_key().to_owned(),
            family: family(
                format!("style:preview-{}", self.creative.counter),
                "Preview".into(),
                self.catalog
                    .bundles
                    .get(&draft.base)
                    .and_then(|i| i.family.as_ref()),
                colors,
            ),
        });
        self.register_themes();
        cx.notify();
    }
}
pub(super) fn read_saved(root: &std::path::Path) -> Vec<Saved> {
    draft::saved(root)
}

pub(crate) fn current(p: &Preferences) -> &str {
    p.experimental
        .workbench_template
        .as_deref()
        .filter(|s| *s != "official")
        .unwrap_or("default")
}

mod popup;
mod styles;
mod view;
mod window;
use crate::features::settings::PreferencesStore;
use gpui::{App, Entity};
pub(crate) use window::{creative_window, open, split_bounds};

fn presets() -> impl Iterator<Item = &'static str> {
    const FIRST: [&str; 4] = ["default", "board", "paper", "soda"];
    FIRST
        .into_iter()
        .chain(TemplateStore::bundled_ids().filter(|id| !FIRST.contains(id)))
}

fn preset_name(id: &str) -> String {
    if id == "default" {
        return crate::localization::t("settings.appearance.style.official").to_string();
    }
    let mut name = id.to_owned();
    name[..1].make_ascii_uppercase();
    name
}

pub(crate) fn menu(p: &Preferences, cx: &App) -> Vec<(String, String, bool)> {
    let Some(handle) = cx.try_global::<super::Handle>() else {
        return Vec::new();
    };
    let store = handle.0.read(cx);
    let mut entries = Vec::new();
    for id in presets()
        .map(str::to_owned)
        .chain(store.creative.saved.keys().cloned())
    {
        let id = id.as_str();
        let title = store
            .creative_name(id)
            .map(str::to_owned)
            .unwrap_or_else(|| preset_name(id));
        let title = if store.creative.saved.get(id).is_some_and(|s| s.native) {
            format!("{title} · GPUI")
        } else {
            title
        };
        entries.push((id.to_owned(), title, current(p) == id));
    }
    entries
}

pub(crate) fn wear(id: &str, prefs: &Entity<PreferencesStore>, cx: &mut App) {
    if super::developer_mode() {
        return;
    }
    let store = super::global(cx);
    let Some(style) = store.read(cx).styles().into_iter().find(|s| s.id == id) else {
        return;
    };
    let is_default = id == "default";
    let sidebar = style
        .views
        .first()
        .filter(|_| !is_default)
        .map(|v| (id.to_owned(), v.clone()));
    prefs.update(cx, |prefs, cx| {
        prefs.change(
            |p| {
                p.experimental.workbench_template = (!is_default).then(|| id.to_owned());
                p.experimental.left_sidebar_template = sidebar;
            },
            cx,
        )
    });
}
