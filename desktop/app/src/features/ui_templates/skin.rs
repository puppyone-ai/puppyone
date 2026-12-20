//! A window chooses a skin independently of the user's installed panel catalog.
use super::{Artwork, TemplateStore};
use gpui::{prelude::*, *};
use po_ui_templates::surface::{Layout, Node, Region, Slot};
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock},
};

#[cfg(test)]
#[derive(Debug, PartialEq)]
pub(crate) struct Program {
    pub digest: String,
    pub module: Vec<u8>,
}
#[derive(Debug, Default, PartialEq, Clone)]
pub struct Skin {
    pub(crate) visuals: po_theme::visuals::ResolvedVisuals,
    pub(crate) native: Option<super::native::Functions>,
    pub(crate) regions: super::native::RegionViews,
    pub(crate) dark: bool,
    #[cfg(test)]
    pub(crate) program: Option<Arc<Program>>,
    pub(crate) scene: Option<Arc<po_ui_templates::ui::Scene>>,
    pub(crate) activity: Option<Arc<po_ui_templates::ui::ActivityLayouts>>,
    pub(crate) layouts: BTreeMap<Region, Layout>,
    pub(crate) panels: BTreeMap<String, Layout>,
    pub(crate) art: BTreeMap<String, Arc<Artwork>>,
    pub(crate) preview: Option<Arc<Artwork>>,
}
/// Rendered preview thumbnail for the built-in Official ADE workspace.
pub fn official_preview(dark: bool) -> Option<Arc<gpui::RenderImage>> {
    static DARK: LazyLock<Option<Arc<gpui::RenderImage>>> = LazyLock::new(|| {
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/ui-templates/official/preview-dark.jpg"
        ));
        super::load::decode_art(bytes.to_vec(), None, None)
            .ok()
            .map(|a| a.image.clone())
    });
    static LIGHT: LazyLock<Option<Arc<gpui::RenderImage>>> = LazyLock::new(|| {
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/ui-templates/official/preview-light.jpg"
        ));
        super::load::decode_art(bytes.to_vec(), None, None)
            .ok()
            .map(|a| a.image.clone())
    });
    if dark { DARK.clone() } else { LIGHT.clone() }
}
pub fn official() -> Arc<Skin> {
    reference(false)
}

pub(super) fn reference(dark: bool) -> Arc<Skin> {
    fn from_source(dark: bool) -> Arc<Skin> {
        let b = super::native::default_bundle_for(dark).expect("compiled Default");
        Arc::new(Skin {
            visuals: po_theme::visuals::ResolvedVisuals::for_mode(dark),
            dark,
            layouts: b.templates,
            activity: b.activity.map(Arc::new),
            ..Default::default()
        })
    }
    static LIGHT: LazyLock<Arc<Skin>> = LazyLock::new(|| from_source(false));
    static DARK: LazyLock<Arc<Skin>> = LazyLock::new(|| from_source(true));
    if dark { DARK.clone() } else { LIGHT.clone() }
}

#[derive(Clone, Copy)]
pub(crate) struct TileMetrics {
    pub edge: f32,
    pub mark: f32,
    pub left: f32,
}

pub(crate) struct PaneHeaderStyle {
    pub header_height: f32,
    pub header_leading: f32,
    pub header_trailing: f32,
    pub header_title_gap: f32,
    pub header_mark: f32,
    pub header_secondary: bool,
    pub location: po_theme::visuals::Location,
}

pub(crate) struct CardColors {
    pub title: Rgba,
    pub selected_title: Option<Rgba>,
    pub selected_bg: Option<Rgba>,
    pub hover: Option<Rgba>,
}

impl Skin {
    pub(crate) fn resolve_pane_header(&self) -> PaneHeaderStyle {
        let c = self.visuals.components;
        PaneHeaderStyle {
            header_height: c.pane_header.height,
            header_leading: c.pane_header.leading,
            header_trailing: c.pane_header.trailing,
            header_mark: c.pane_header.mark,
            header_title_gap: c.pane_header.title_gap,
            header_secondary: c.pane_header.secondary,
            location: c.pane_header.location,
        }
    }

    pub(crate) fn resolve_path_heading(&self) -> po_theme::visuals::PathHeading {
        self.visuals.components.path_heading
    }

    pub(crate) fn resolve_drawer(&self) -> po_theme::visuals::DrawerStyle {
        self.visuals.components.drawer
    }

    pub(crate) fn resolve_computer_tile(&self) -> TileMetrics {
        let root = self.root(Region::ComputerTile);
        let v = &self.visuals;
        let edge = root
            .paint
            .width_px()
            .map_or(v.components.computer_tile.size, f32::from);
        let mark = root
            .find(Slot::ComputerIcon)
            .and_then(|n| n.paint.width_px())
            .map_or(v.components.computer_tile.mark, f32::from);
        TileMetrics {
            edge,
            mark,
            left: (v.components.computer_tile.center - edge / 2.).max(0.),
        }
    }

    pub(super) fn validate_tile(&self) -> Result<(), String> {
        let tile = self.resolve_computer_tile();
        let p = &self.root(Region::ComputerTile).paint;
        if tile.mark + f32::from(p.horizontal_inset().max(p.vertical_inset())) > tile.edge
            || tile.edge > self.visuals.sidebar.rail_width
        {
            return Err("ComputerTile: icon and insets must fit the tile and the rail".into());
        }
        Ok(())
    }

    pub(crate) fn resolve_chat_card(
        &self,
        t: &crate::theme::Theme,
        lit: bool,
        draft: bool,
        unread: bool,
    ) -> CardColors {
        use po_ui_templates::surface::TitleColor;
        let s = self.root(Region::ChatCard).states;
        let selected_title = s.selected_text.filter(|_| lit).map(rgba);
        let title = selected_title.unwrap_or_else(|| {
            if draft {
                t.ink_tertiary()
            } else if lit || unread {
                t.text
            } else {
                match s.title.unwrap_or(TitleColor::SidebarText) {
                    TitleColor::SidebarText => t.sidebar_text,
                    TitleColor::Text => t.text,
                    TitleColor::Rgba(color) => crate::theme::template_color(color),
                }
            }
        });
        let selected_bg = s.selected.filter(|_| lit).map(rgba);
        CardColors {
            title,
            selected_title,
            selected_bg,
            hover: s.hover.map(rgba).or(selected_bg),
        }
    }

    pub(crate) fn has_live_view(&self) -> bool {
        #[cfg(test)]
        if self.program.is_some() {
            return true;
        }
        self.native.is_some()
    }

    /// Install one replacement against the reference, never against the last
    /// theme worn in this window. Validate the final insets before publishing.
    #[cfg(test)]
    pub(crate) fn set_layout(&mut self, region: Region, layout: Layout) -> Result<(), String> {
        self.set_layout_from(&official(), region, layout)
    }

    pub(super) fn set_layout_from(
        &mut self,
        reference: &Skin,
        region: Region,
        mut layout: Layout,
    ) -> Result<(), String> {
        if let Some(base) = reference.layouts.get(&region) {
            layout.inherit(base, region)?;
        }
        self.layouts.insert(region, layout);
        Ok(())
    }

    pub fn layout(&self, r: Region) -> &Layout {
        &self.layouts[&r]
    }
    pub fn root(&self, r: Region) -> &Node {
        &self.layout(r).root
    }

    fn page_view(
        &self,
        region: Region,
    ) -> Option<po_ui_templates::native::RenderRegion<po_ui_templates::native::PageUi>> {
        match region {
            Region::Git => self.regions.git,
            Region::History => self.regions.history,
            Region::HostTools => self.regions.host_tools,
            Region::Browser => self.regions.browser,
            Region::Screen => self.regions.screen,
            Region::Preview => self.regions.preview,
            _ => None,
        }
    }

    pub(crate) fn custom_screen_controls(&self) -> bool {
        self.page_view(Region::Screen).is_some()
            || (self.custom(Region::Screen).is_some()
                && self.layout(Region::Screen) != reference(self.dark).layout(Region::Screen))
    }

    /// More specialized native layouts can opt into their existing grouped view.
    pub fn custom(&self, region: Region) -> Option<&Node> {
        let root = self.root(region);
        (self.page_view(region).is_some() || root.find(Slot::NativeBody).is_none()).then_some(root)
    }
    pub fn page(
        &self,
        region: Region,
        elements: impl IntoIterator<Item = (Slot, AnyElement)>,
    ) -> Div {
        let root = self.root(region);
        if let Some(render) = self.page_view(region) {
            let mut ui = po_ui_templates::native::PageUi::new(region, self.dark, elements);
            return div()
                .relative()
                .size_full()
                .flex()
                .flex_col()
                .min_w_0()
                .min_h_0()
                .overflow_hidden()
                .children(self.page_background(region))
                .child(render(&mut ui))
                .children(ui.remaining());
        }
        let frame = div()
            .relative()
            .flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .when(root.slot == Slot::Column, |d| d.flex_col())
            .gap(px(root.gap_px() as f32));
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

    /// Pass only visual values into FileBench. Document contents never
    /// cross this boundary, including on a live template reload.
    pub fn reading_style(&self) -> crate::file_bench::registry::ReadingStyle {
        let layout = self.layout(Region::FileMarkdown);
        let root = &layout.root;
        let paragraph = root.find(Slot::Paragraph).map(|node| &node.paint);
        let ink = |slot| root.find(slot).and_then(|n| n.paint.ink()).map(gpui::rgba);
        let fill = |slot| {
            root.find(slot)
                .and_then(|n| n.paint.background)
                .map(gpui::rgba)
        };
        crate::file_bench::registry::ReadingStyle {
            paper: root.paint.background.map(gpui::rgba),
            width: layout.metrics.width,
            gutter: layout.metrics.gutter,
            text: ink(Slot::Paragraph),
            size: paragraph.and_then(|p| p.font_px()),
            line_height: paragraph.and_then(|p| p.line_px()),
            heading: ink(Slot::Heading),
            quote: ink(Slot::Quote),
            code_text: ink(Slot::CodeBlock),
            code_background: fill(Slot::CodeBlock),
            table_text: ink(Slot::Table),
            table_background: fill(Slot::Table),
            drawer: None,
        }
    }

    /// Resolved presentation for an editor mounted in the Agent right drawer:
    /// begins with the skin's `components.drawer.reading` and lets any explicit
    /// `Region::FileMarkdown` template slot overrides layer on top.
    pub(crate) fn drawer_reading_style(&self) -> crate::file_bench::registry::ReadingStyle {
        let mut style = self.reading_style();
        style.drawer = self.visuals.components.drawer.reading;
        style
    }

    pub(crate) fn chat_layout(&self) -> Option<&po_ui_templates::ui::View> {
        let chat = &self.scene.as_ref()?.chat;
        static DEFAULT: LazyLock<po_ui_templates::ui::View> = LazyLock::new(|| {
            po_ui_templates::ui::Scene::render(&Default::default(), Default::default()).chat
        });
        (chat != &*DEFAULT).then_some(chat)
    }
    pub(crate) fn stream_style(&self) -> Option<&po_ui_templates::ui::Style> {
        self.chat_layout()?
            .find(&po_ui_templates::ui::Kind::Stream)
            .map(|n| &n.style)
    }
    pub(crate) fn compact_header(&self) -> Option<&po_ui_templates::ui::Style> {
        use po_ui_templates::ui::Kind;
        self.scene
            .as_ref()
            .and_then(|s| s.root.find(&Kind::Workbench))
            .filter(|v| v.style.compact == Some(true))
            .map(|v| &v.style)
    }
    /// Preserve explicit template geometry, materials and full-height editors.
    pub(crate) fn floating_composer(&self) -> bool {
        self.chat_layout().is_none()
            && self.root(Region::Layout) == reference(self.dark).root(Region::Layout)
            && self.root(Region::Composer).paint.background.is_none()
            && self.regions.composer.is_none()
    }

    /// A custom composer owns its slot order, even when it also floats.
    pub(crate) fn default_composer(&self) -> bool {
        self.chat_layout().is_none()
            && self.regions.composer.is_none()
            && self.root(Region::Composer) == reference(self.dark).root(Region::Composer)
    }

    pub(crate) fn composer_style(&self) -> Option<&po_ui_templates::ui::Style> {
        self.chat_layout()?
            .find(&po_ui_templates::ui::Kind::Composer)
            .map(|v| &v.style)
    }
    pub(crate) fn fill_composer(&self) -> bool {
        self.composer_style().is_some_and(|s| s.flex)
    }
    pub(crate) fn compact_composer(&self) -> bool {
        self.composer_style()
            .is_some_and(|s| s.compact == Some(true))
    }
    pub(crate) fn turn_style(
        &self,
        slot: po_ui_templates::ui::Kind,
    ) -> Option<&po_ui_templates::ui::Style> {
        self.turn_layout()?.find(&slot).map(|n| &n.style)
    }
    pub(crate) fn composer_width(&self) -> f32 {
        if let Some(width) = self.composer_style().and_then(|s| s.max_w.or(s.w)) {
            return width;
        }
        match self.layout(Region::Layout).metrics.composer_width {
            Some(0) => 8192.,
            Some(w) => w as f32,
            None => self.width(),
        }
    }
    pub(crate) fn turn_layout(&self) -> Option<&po_ui_templates::ui::View> {
        let turn = &self.scene.as_ref()?.turn;
        static DEFAULT: LazyLock<po_ui_templates::ui::View> = LazyLock::new(|| {
            po_ui_templates::ui::Scene::render(&Default::default(), Default::default()).turn
        });
        (turn != &*DEFAULT).then_some(turn)
    }
    pub fn width(&self) -> f32 {
        if let Some(w) = self.stream_style().and_then(|s| s.max_w) {
            return w.clamp(160., 8192.);
        }
        self.layout(Region::Layout)
            .metrics
            .width
            .or_else(|| official().layout(Region::Layout).metrics.width)
            .unwrap_or(160) as f32
    }
    pub fn gutter(&self) -> f32 {
        if let Some(px) = self.stream_style().and_then(|s| s.gutter) {
            return px;
        }
        self.layout(Region::Layout)
            .metrics
            .gutter
            .or_else(|| official().layout(Region::Layout).metrics.gutter)
            .unwrap_or_default() as f32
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
/// An installed package as Settings › Appearance offers it: a whole look
/// (`themed`), sidebar views, or both, and maybe its own colours. Packages
/// with only panels are not styles.
#[derive(Clone)]
pub struct Style {
    pub id: String,
    pub themed: bool,
    pub views: Vec<String>,
    /// It carries its own colours (exported from `theme.rs`).
    pub colors: bool,
    /// Rendered window preview thumbnail for the current appearance (`preview-{light,dark}.jpg`).
    pub preview: Option<Arc<gpui::RenderImage>>,
    /// The package's first wallpaper artwork in the current appearance, as a fallback.
    pub picture: Option<Arc<gpui::RenderImage>>,
    /// Without a preview or wallpaper, its own page colour paints the card.
    pub tint: Option<gpui::Rgba>,
}
impl TemplateStore {
    pub fn styles(&self) -> Vec<Style> {
        let ids: std::collections::BTreeSet<&String> = self
            .catalog
            .bundles
            .keys()
            .chain(self.catalog.packages.keys())
            .collect();
        ids.into_iter()
            .filter_map(|id| {
                let bundle = self.catalog.bundles.get(id);
                let themed = bundle.is_some_and(|b| b.themed);
                let views = self.views(id);
                let names: Vec<String> = views
                    .map(|v| v.keys().cloned().collect())
                    .unwrap_or_default();
                if !themed && names.is_empty() {
                    return None;
                }
                let preview = bundle
                    .and_then(|b| b.appearance(self.dark).preview.as_ref())
                    .map(|a| a.image.clone());
                let picture = bundle
                    .and_then(|b| b.appearance(self.dark).art.values().next())
                    .map(|a| a.image.clone())
                    .or_else(|| {
                        views?
                            .values()
                            .find_map(|v| v.artwork.as_ref().map(|a| a.image.clone()))
                    });
                // The first page the package paints, in the reading order of
                // the window: workbench, panes, then the drawer's pages.
                let tint = bundle.and_then(|b| {
                    let skin = b.appearance(self.dark);
                    [
                        Region::Workbench,
                        Region::Pane,
                        Region::Launcher,
                        Region::Layout,
                        Region::Drawer,
                        Region::Files,
                        Region::FileMarkdown,
                        Region::Markdown,
                    ]
                    .into_iter()
                    .find_map(|r| skin.layouts.get(&r)?.root.paint.background)
                    .map(gpui::rgba)
                });
                Some(Style {
                    id: id.clone(),
                    themed,
                    views: names,
                    colors: bundle.is_some_and(|b| b.family.is_some()),
                    preview,
                    picture,
                    tint,
                })
            })
            .collect()
    }
    /// A package sidebar view's own picture, for its card.
    pub fn view_picture(&self, package: &str, view: &str) -> Option<Arc<gpui::RenderImage>> {
        let view = self.views(package)?.get(view)?;
        view.artwork.as_ref().map(|a| a.image.clone())
    }
    #[cfg(test)]
    pub fn workbenches(&self) -> Vec<String> {
        self.catalog
            .bundles
            .iter()
            .filter(|(_, b)| b.themed)
            .map(|(id, _)| id.clone())
            .collect()
    }
    pub fn skin(&self, choice: Option<&str>) -> Arc<Skin> {
        self.workbench_choice(choice)
            .and_then(|id| self.catalog.bundles.get(id))
            .filter(|b| b.themed)
            .map(|b| b.appearance(self.dark).clone())
            .unwrap_or_else(|| reference(self.dark))
    }
    pub fn panels(&self) -> Vec<(String, String)> {
        self.catalog
            .bundles
            .iter()
            .flat_map(|(id, b)| b.skin.panels.keys().map(|p| (id.clone(), p.clone())))
            .collect()
    }
    pub fn panel(&self, package: &str, id: &str) -> Option<Arc<Skin>> {
        let b = self.catalog.bundles.get(package)?.appearance(self.dark);
        b.panels.contains_key(id).then(|| b.clone())
    }
}
#[derive(Clone, PartialEq)]
pub(super) struct Installed {
    #[cfg(test)]
    pub manifest: Option<blake3::Hash>,
    pub family: Option<po_theme::Family>,
    pub themed: bool,
    pub skin: Arc<Skin>,
    pub dark: Option<(super::Views, Arc<Skin>)>,
}
impl Installed {
    pub(super) fn appearance(&self, dark: bool) -> &Arc<Skin> {
        if dark && let Some((_, skin)) = &self.dark {
            skin
        } else {
            &self.skin
        }
    }
}
