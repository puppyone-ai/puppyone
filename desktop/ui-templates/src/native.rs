//! Native Rust entry points. Each process owns its GPUI objects. There is no
//! serialized tree or dynamic-library interface for GPUI elements.
use crate::{
    bundle::{Bundle, IMAGE_LIMIT, PORTRAIT_AREA, asset_limit, image_name},
    surface::{Region, Widget},
    ui::Overrides,
};
use gpui_kit::{AnyElement, Div, IntoElement};
use std::collections::BTreeMap;

mod regions;
pub use regions::*;

pub mod prelude {
    pub use super::{Ui, regions::*};
    pub use gpui_kit::{self, *};
}

/// Single-owner mounts. Taking a child twice returns an empty element instead
/// of mounting an editor, focus handle or terminal twice.
pub struct Ui {
    pub sidebar: Option<Div>,
    pub workbench: Option<AnyElement>,
    pub drawer: Option<Div>,
    pub panels: BTreeMap<String, AnyElement>,
    pub dark: bool,
}
impl Ui {
    /// A normal GPUI container at the saved width. Use e.g.
    /// ui.sidebar().map(|pane| pane.w(px(240.))) to resize it.
    pub fn sidebar(&mut self) -> Option<Div> {
        self.sidebar.take()
    }
    pub fn workbench(&mut self) -> AnyElement {
        self.workbench
            .take()
            .unwrap_or_else(|| gpui_kit::div().into_any_element())
    }
    /// The visible drawer with its current native width.
    pub fn context_drawer(&mut self) -> Option<Div> {
        self.drawer.take()
    }
    /// Take a panel from this appearance once. Unused panels are never mounted.
    pub fn panel(&mut self, name: &str) -> Option<AnyElement> {
        self.panels.remove(name)
    }
    pub fn is_dark(&self) -> bool {
        self.dark
    }
}
pub type Root = fn(&mut Ui) -> AnyElement;
pub type Build = fn(&mut Bundle) -> Result<(), String>;
pub type Files = BTreeMap<String, &'static [u8]>;

/// Existing hand-written registrations keep the original component callback.
pub struct Style<C = crate::visuals::Components> {
    pub id: &'static str,
    pub build: Build,
    pub views: Option<Overrides>,
    pub visuals: Option<fn(bool) -> crate::visuals::Visuals>,
    pub components: Option<fn(&crate::visuals::Visuals, bool) -> C>,
    pub root: Option<Root>,
    pub files: Files,
}

impl Style {
    pub fn new(id: &'static str, build: Build) -> Self {
        Self::with_component_type(id, build)
    }
}

pub type GroupedStyle = Style<crate::visuals::ComponentStyles>;

impl<C> Style<C> {
    pub fn with_component_type(id: &'static str, build: Build) -> Self {
        Self {
            id,
            build,
            views: None,
            visuals: None,
            components: None,
            root: None,
            files: Files::new(),
        }
    }
    pub fn appearance(&self, dark: bool) -> Result<Bundle, String> {
        crate::for_appearance(dark, || {
            let mut data = Bundle {
                id: self.id.to_owned(),
                schema_version: 2,
                ..Bundle::default()
            };
            (self.build)(&mut data)?;
            for area in data.image_areas() {
                let variant = if dark { "dark" } else { "light" };
                let path = if area == PORTRAIT_AREA {
                    data.portrait_path().ok_or("missing portrait")?.to_owned()
                } else {
                    let path = format!("{area}/wallpaper.{variant}.jpg");
                    if self.files.contains_key(&path) {
                        path
                    } else {
                        format!("{area}/wallpaper.jpg")
                    }
                };
                let bytes = self
                    .files
                    .get(&path)
                    .ok_or_else(|| format!("Missing {path}"))?;
                if bytes.len() > asset_limit(area) {
                    return Err(format!("Image too large: {path}"));
                }
                data.images
                    .insert(area.to_owned(), blake3::hash(bytes).to_hex().to_string());
            }
            if data.theme.is_some()
                || !data.templates.is_empty()
                || !data.panels.is_empty()
                || !data.sidebar.is_empty()
            {
                data.validate(self.id)?;
            }
            Ok(data)
        })
    }
    pub fn assets(&self) -> Result<Files, String> {
        let mut files = Files::new();
        for (name, bytes) in &self.files {
            let Some((area, _)) = name.rsplit_once('/') else {
                continue;
            };
            let digest = blake3::hash(bytes).to_hex();
            let area = if name.starts_with("assets/images/") {
                PORTRAIT_AREA
            } else {
                area
            };
            files.insert(format!("{area}/{}", image_name(area, &digest)?), *bytes);
        }
        if files.values().map(|bytes| bytes.len()).sum::<usize>() > IMAGE_LIMIT {
            return Err("Style artwork exceeds 2 MiB".into());
        }
        Ok(files)
    }
}
pub fn region(data: &mut Bundle, area: &str, name: &str, widget: Widget) -> Result<(), String> {
    let key = Region::from_source(area, name)?;
    let layout = widget
        .export(key)
        .map_err(|e| format!("{area}/{name}.rs: {e}"))?;
    if key == Region::Panel {
        data.panels.insert(name.into(), layout);
    } else if data.templates.insert(key, layout).is_some() {
        return Err(format!("Duplicate region {key:?}"));
    }
    Ok(())
}
