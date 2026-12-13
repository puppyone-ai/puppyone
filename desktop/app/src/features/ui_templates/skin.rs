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

    /// More specialized native layouts can opt into their existing grouped view.
    pub fn custom(&self, region: Region) -> Option<&Node> {
        let root = self.root(region);
        root.find(Slot::NativeBody).is_none().then_some(root)
    }
    pub fn page(
        &self,
        region: Region,
        elements: impl IntoIterator<Item = (Slot, AnyElement)>,
    ) -> Div {
        let root = self.root(region);
        let frame = div()
            .relative()
            .flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(root.slot == Slot::Column, |d| d.flex_col())
            .gap(px(root.gap as f32));
        root.paint
            .without_background()
            .apply(frame, false)
            .children(self.page_background(region))
            .children(super::controls(root, elements))
    }

    /// Page colors also tint their wallpaper. Keep the original drawer's
    /// solid base color behind its image for existing workbench themes.
    pub fn page_background(&self, region: Region) -> Option<AnyElement> {
        let background = self.background(region)?;
        let node = self.root(region);
        if let Some(tint) = node.paint.background.map(gpui::rgba)
            && node.find(Slot::Wallpaper).is_some()
        {
            return Some(
                div()
                    .absolute()
                    .inset_0()
                    .child(background)
                    .child(div().absolute().inset_0().bg(tint))
                    .into_any_element(),
            );
        }
        Some(background)
    }

    /// The enclosing virtual list keeps its own hit target and line metrics.
    pub fn record(
        &self,
        title: String,
        meta: Option<AnyElement>,
        status: Option<AnyElement>,
    ) -> AnyElement {
        let root = self.root(Region::Record);
        let mut elements = vec![(
            Slot::RecordTitle,
            div().min_w_0().truncate().child(title).into_any_element(),
        )];
        if let Some(meta) = meta {
            elements.push((Slot::RecordMeta, meta));
        }
        if let Some(status) = status {
            elements.push((Slot::RecordStatus, status));
        }
        super::group(root)
            .flex_1()
            .overflow_hidden()
            .debug_selector(|| "drawer-history-record".into())
            .children(super::controls(root, elements))
            .into_any_element()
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
