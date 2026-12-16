//! Built-in styles and the explicitly compiled developer entry share these
//! constructors. This path does not read any installed package or evaluate Wasm.
use super::{Catalog, load};
use po_ui_templates::{
    bundle::Bundle,
    native::{Regions, Root, Style},
    ui::Overrides,
};
use std::sync::OnceLock;

type RegionBuilder = fn(Regions) -> Regions;
include!(concat!(env!("OUT_DIR"), "/native_styles.rs"));

#[derive(Debug, Clone)]
pub(crate) struct RegionViews(std::sync::Arc<Regions>);
impl Default for RegionViews {
    fn default() -> Self {
        static REFERENCE: OnceLock<RegionViews> = OnceLock::new();
        REFERENCE
            .get_or_init(|| {
                Self(std::sync::Arc::new(preset_default::regions(
                    Regions::default(),
                )))
            })
            .clone()
    }
}
impl std::ops::Deref for RegionViews {
    type Target = Regions;
    fn deref(&self) -> &Regions {
        &self.0
    }
}
impl PartialEq for RegionViews {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

type InstallStyle = dyn Fn(&mut Catalog) -> Result<(), String> + Send + Sync;

pub(crate) struct Developer {
    pub(super) id: &'static str,
    install: Box<InstallStyle>,
}

#[cfg(feature = "native-ui-sdk")]
impl Developer {
    pub(crate) fn new<C: po_theme::visuals::IntoComponentStyles + 'static>(
        style: Style<C>,
        regions: RegionBuilder,
    ) -> Self {
        Self {
            id: style.id,
            install: Box::new(move |catalog| {
                install_with_regions(catalog, &style, &Default::default(), regions)
            }),
        }
    }
}
pub(crate) static DEVELOPER: OnceLock<Developer> = OnceLock::new();
pub(crate) fn reject(error: &str) -> ! {
    if let Some(ready) = std::env::var_os("PUPPYONE_NATIVE_READY") {
        let _ = std::fs::write(
            std::path::PathBuf::from(ready).with_extension("error"),
            error,
        );
    }
    eprintln!("Developer style failed: {error}");
    std::process::exit(1);
}
pub(super) fn is_developer_id(id: &str) -> bool {
    DEVELOPER.get().is_some_and(|s| s.id == id)
}
#[derive(Clone, Copy)]
pub(crate) struct Functions {
    pub id: &'static str,
    pub views: Overrides,
    pub root: Option<Root>,
}
impl PartialEq for Functions {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl std::fmt::Debug for Functions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Native").field(&self.id).finish()
    }
}

pub(super) fn default_bundle() -> Result<Bundle, String> {
    default_bundle_for(false)
}
pub(super) fn default_bundle_for(dark: bool) -> Result<Bundle, String> {
    preset_default::style().appearance(dark)
}

fn install<C: po_theme::visuals::IntoComponentStyles>(
    catalog: &mut Catalog,
    style: &Style<C>,
    previews: &super::distribution::Files,
) -> Result<(), String> {
    install_with_regions(catalog, style, previews, preset_regions(style.id))
}

fn install_with_regions<C: po_theme::visuals::IntoComponentStyles>(
    catalog: &mut Catalog,
    style: &Style<C>,
    previews: &super::distribution::Files,
    build: impl FnOnce(Regions) -> Regions,
) -> Result<(), String> {
    let id = style.id;
    let mut light = style.appearance(false)?;
    let mut dark = style.appearance(true)?;
    if light.theme.as_ref().is_some_and(|t| t.is_neutral(false))
        && dark.theme.as_ref().is_some_and(|t| t.is_neutral(true))
    {
        light.theme = None;
        dark.theme = None;
    }
    let assets = style.assets()?;
    let functions = (style.views.is_some() || style.root.is_some()).then(|| Functions {
        id,
        views: style.views.unwrap_or_default(),
        root: style.root,
    });
    let (views, mut installed) =
        load::resolve(id, light, Some(dark), functions, catalog, |area, file| {
            if area.is_empty() {
                previews.get(&std::path::Path::new(id).join(file)).cloned()
            } else {
                assets.get(&format!("{area}/{file}")).map(|b| b.to_vec())
            }
            .ok_or_else(|| format!("No asset {area}/{file}"))
        })?;
    if style.visuals.is_some() || style.components.is_some() {
        use po_ui_templates::visuals::{ComponentStyles, ResolvedVisuals, Visuals};
        // Both modes must be valid before either enters the catalog.
        let resolve = |dark| -> Result<_, String> {
            let v = style.visuals.unwrap_or(Visuals::for_mode)(dark);
            v.validate()?;
            let c = match style.components {
                Some(build) => build(&v, dark).into_styles(&v, dark),
                None => ComponentStyles::for_mode(&v, dark),
            };
            c.validate()?;
            Ok(ResolvedVisuals::new(v, c))
        };
        let day = resolve(false)?;
        let night = resolve(true)?;
        std::sync::Arc::make_mut(&mut installed.skin).visuals = day;
        if let Some((_, skin)) = &mut installed.dark {
            std::sync::Arc::make_mut(skin).visuals = night;
        }
        installed.themed = true;
    }
    let base = RegionViews::default();
    let mut views_for_style = build((*base).clone());
    // A sparse registration cannot remove the default window drag/interaction hook.
    views_for_style.pane_header = views_for_style.pane_header.or(base.pane_header);
    let regions = RegionViews(std::sync::Arc::new(views_for_style));
    std::sync::Arc::make_mut(&mut installed.skin).regions = regions.clone();
    if let Some((_, skin)) = &mut installed.dark {
        std::sync::Arc::make_mut(skin).regions = regions;
    }
    for dark in [false, true] {
        installed.appearance(dark).validate_tile()?;
    }
    catalog.bundles.insert(id.into(), installed);
    catalog.packages.insert(id.into(), views);
    Ok(())
}

#[cfg(test)]
pub(crate) fn install_native_for_test<C: po_theme::visuals::IntoComponentStyles>(
    cx: &mut gpui::App,
    style: &Style<C>,
) {
    super::global(cx).update(cx, |store, cx| {
        install(&mut store.catalog, style, &Default::default()).unwrap();
        cx.notify();
    });
}

#[cfg(test)]
pub(crate) fn install_regions_for_test(cx: &mut gpui::App, id: &'static str, views: Regions) {
    let mut style = Style::new(id, |_| Ok(()));
    style.visuals = Some(po_theme::visuals::Visuals::for_mode);
    super::global(cx).update(cx, |store, cx| {
        install_with_regions(&mut store.catalog, &style, &Default::default(), |_| views).unwrap();
        cx.notify();
    });
}

pub(super) fn catalog() -> Result<Catalog, String> {
    let mut c = Catalog::default();
    let previews = super::presets::previews()?;
    for style in definitions() {
        install(&mut c, &style, &previews).map_err(|e| format!("{}: {e}", style.id))?;
    }
    if let Some(style) = DEVELOPER.get() {
        (style.install)(&mut c)?;
    }
    Ok(c)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/ui/integration/po_app/ui_templates/native_styles.rs"]
mod integration_tests;
