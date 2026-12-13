//! A window chooses a skin independently of the user's installed panel catalog.
use super::{Artwork, TemplateStore};
use gpui::{prelude::*, *};
use po_ui_templates::{
    bundle::Bundle,
    surface::{Layout, Node, Region, Slot},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};

#[derive(Debug, Default, PartialEq)]
pub struct Skin {
    pub(crate) layouts: BTreeMap<Region, Layout>,
    pub(crate) panels: BTreeMap<String, Layout>,
    pub(crate) art: BTreeMap<String, Arc<Artwork>>,
}
pub fn official() -> Arc<Skin> {
    static DEFAULT: LazyLock<Arc<Skin>> = LazyLock::new(|| {
        let b = Bundle::parse(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/ui-templates/official/workbench.json"
            )),
            "official",
        )
        .expect("embedded official layouts");
        Arc::new(Skin {
            layouts: b.templates,
            ..Default::default()
        })
    });
    DEFAULT.clone()
}
impl Skin {
    pub fn layout(&self, r: Region) -> &Layout {
        &self.layouts[&r]
    }
    pub fn root(&self, r: Region) -> &Node {
        &self.layout(r).root
    }
    pub fn width(&self) -> f32 {
        self.layout(Region::Layout).metrics.width.unwrap_or(680) as f32
    }
    pub fn gutter(&self) -> f32 {
        self.layout(Region::Layout).metrics.gutter.unwrap_or(24) as f32
    }
    pub fn has_background(&self, r: Region) -> bool {
        let n = self.root(r);
        n.paint.background.is_some() || n.find(Slot::Wallpaper).is_some()
    }
    pub fn background(&self, r: Region) -> Option<AnyElement> {
        let node = self.root(r);
        background(node, self.art.get(r.area()))
    }
}
pub(crate) fn background(root: &Node, image: Option<&Arc<Artwork>>) -> Option<AnyElement> {
    let image = image.filter(|_| root.find(Slot::Wallpaper).is_some());
    if root.paint.background.is_none() && image.is_none() {
        return None;
    }
    Some(
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .when_some(root.paint.background.map(gpui::rgba), |d, c| d.bg(c))
            .children(image.map(|a| {
                img(a.image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Cover)
            }))
            .into_any_element(),
    )
}
impl TemplateStore {
    pub fn workbenches(&self) -> Vec<String> {
        self.catalog
            .bundles
            .iter()
            .filter(|(_, b)| b.themed)
            .map(|(id, _)| id.clone())
            .collect()
    }
    pub fn skin(&self, choice: Option<&str>) -> Arc<Skin> {
        choice
            .and_then(|id| self.catalog.bundles.get(id))
            .filter(|b| b.themed)
            .map(|b| b.skin.clone())
            .unwrap_or_else(official)
    }
    pub fn panels(&self) -> Vec<(String, String)> {
        self.catalog
            .bundles
            .iter()
            .flat_map(|(id, b)| b.skin.panels.keys().map(|p| (id.clone(), p.clone())))
            .collect()
    }
    pub fn panel(&self, package: &str, id: &str) -> Option<Arc<Skin>> {
        let b = &self.catalog.bundles.get(package)?.skin;
        b.panels.contains_key(id).then(|| b.clone())
    }
}
#[derive(Clone, PartialEq)]
pub(super) struct Installed {
    pub themed: bool,
    pub skin: Arc<Skin>,
}
