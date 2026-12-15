//! v2 stores one snapshot. v3 binds two validated snapshots and their artwork
//! to one selection, so the application can switch appearance without executing Rust.
use crate::{
    package::{MAX_VIEWS, valid_id},
    sidebar::View,
    surface::{Layout, Region},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const LIMIT: usize = 256 * 1024;
pub const IMAGE_LIMIT: usize = 2 * crate::package::MAX_WALLPAPER_BYTES;

#[derive(Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub schema_version: u8,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<crate::theme::Snapshot>,
    #[serde(default)]
    pub templates: BTreeMap<Region, Layout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<puppyone_ui::ActivityLayouts>,
    #[serde(default)]
    pub panels: BTreeMap<String, Layout>,
    #[serde(default)]
    pub sidebar: BTreeMap<String, View>,
    #[serde(default)]
    pub images: BTreeMap<String, String>,
}
pub const PORTRAIT_AREA: &str = "assets/images";
pub fn asset_limit(area: &str) -> usize {
    if area == PORTRAIT_AREA {
        IMAGE_LIMIT
    } else {
        crate::package::MAX_WALLPAPER_BYTES
    }
}
pub fn image_name(area: &str, digest: &str) -> Result<String, String> {
    if area == PORTRAIT_AREA {
        let hash = blake3::Hash::from_hex(digest).map_err(|_| "invalid image digest")?;
        return Ok(format!("{}.png", hash.to_hex()));
    }
    asset_name(digest)
}
impl Bundle {
    pub fn portrait_path(&self) -> Option<&str> {
        self.templates
            .get(&Region::Launcher)?
            .root
            .find(crate::surface::Slot::Portrait)
            .map(|n| n.value.as_str())
    }
    pub fn image_areas(&self) -> BTreeSet<&'static str> {
        let mut areas = BTreeSet::new();
        if self.portrait_path().is_some() {
            areas.insert(PORTRAIT_AREA);
        }
        if self.sidebar.values().any(View::has_wallpaper) {
            areas.insert("agent_sidebar");
        }
        for (region, layout) in &self.templates {
            if layout.wallpaper() {
                areas.insert(region.area());
            }
        }
        if self.panels.values().any(Layout::wallpaper) {
            areas.insert("panels");
        }
        areas
    }
    pub fn parse(bytes: &[u8], id: &str) -> Result<Self, String> {
        if bytes.len() > LIMIT {
            return Err("bundle exceeds 256 KiB".into());
        }
        let b: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        b.validate(id)?;
        Ok(b)
    }

    pub(crate) fn validate(&self, id: &str) -> Result<(), String> {
        let b = self;
        if b.schema_version != 2
            || b.id != id
            || !valid_id(id)
            || b.templates.contains_key(&Region::Panel)
            || b.panels.len() > MAX_VIEWS
            || b.sidebar.len() > MAX_VIEWS
            || b.theme.is_none()
                && b.templates.is_empty()
                && b.panels.is_empty()
                && b.sidebar.is_empty()
        {
            return Err("invalid bundle version, id, template or count".into());
        }
        if let Some(activity) = &b.activity {
            if !b.templates.contains_key(&Region::Activity) {
                return Err("activity variants require an activity region".into());
            }
            activity.validate()?;
        }
        if let Some(theme) = &b.theme {
            theme.entry(false)?;
        }
        for (&region, layout) in &b.templates {
            layout.validate(region)?;
        }
        for (name, panel) in &b.panels {
            if !valid_id(name) {
                return Err("invalid panel id".into());
            }
            panel.validate(Region::Panel)?;
        }
        for (name, view) in &b.sidebar {
            if !valid_id(name) {
                return Err("invalid sidebar view id".into());
            }
            view.validate()?;
        }
        if b.image_areas() != b.images.keys().map(String::as_str).collect()
            || b.images
                .values()
                .any(|v| blake3::Hash::from_hex(v).is_err())
        {
            return Err("wallpaper manifest mismatch".into());
        }
        Ok(())
    }
}

/// Allow the two v2 payloads plus their envelope. Each mode retains v2 limits.
pub const PAIR_LIMIT: usize = 2 * LIMIT + 1024;

#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Adaptive {
    pub schema_version: u8,
    pub id: String,
    pub light: Bundle,
    pub dark: Bundle,
}

impl Adaptive {
    pub fn parse(bytes: &[u8], id: &str) -> Result<Self, String> {
        if bytes.len() > PAIR_LIMIT {
            return Err("oversized appearance bundle".into());
        }
        let pair: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if pair.schema_version != 3 || pair.id != id {
            return Err("invalid appearance bundle id or version".into());
        }
        for b in [&pair.light, &pair.dark] {
            b.validate(id)?;
            if serde_json::to_vec(b).map_err(|e| e.to_string())?.len() > LIMIT {
                return Err("appearance payload exceeds 256 KiB".into());
            }
        }
        if pair.light.theme.is_some() != pair.dark.theme.is_some()
            || pair.light.activity.is_some() != pair.dark.activity.is_some()
            || pair.light.templates.keys().ne(pair.dark.templates.keys())
            || pair.light.panels.keys().ne(pair.dark.panels.keys())
            || pair.light.sidebar.keys().ne(pair.dark.sidebar.keys())
        {
            return Err(
                "both appearances must provide the same regions, panels and sidebar views".into(),
            );
        }
        Ok(pair)
    }
}

/// V3 assets are immutable and published before the manifest. Digest spelling
/// comes only from a validated digest, never from a file name in a package.
pub fn asset_name(digest: &str) -> Result<String, String> {
    let hash = blake3::Hash::from_hex(digest).map_err(|_| "invalid wallpaper digest")?;
    Ok(format!("{}.jpg", hash.to_hex()))
}

// Keep the original fn() -> Widget entry point working. Let Rust resolve
// the function signature, without reading or interpreting author syntax.
#[doc(hidden)]
pub trait ActivitySource<Args> {
    fn export(self, bundle: &mut Bundle) -> Result<crate::surface::Widget, String>;
}
impl<F: Fn() -> crate::surface::Widget> ActivitySource<()> for F {
    fn export(self, _: &mut Bundle) -> Result<crate::surface::Widget, String> {
        Ok(self())
    }
}
impl<F: Fn(&puppyone_ui::Activity) -> puppyone_ui::View> ActivitySource<puppyone_ui::Activity>
    for F
{
    fn export(self, bundle: &mut Bundle) -> Result<crate::surface::Widget, String> {
        use crate::surface::{activity, activity_body};
        let layouts = puppyone_ui::ActivityLayouts::compile(crate::is_dark(), self)?;
        let root = if layouts.has_steps() {
            activity().show_steps()
        } else {
            activity()
        };
        bundle.activity = Some(layouts);
        Ok(root.child(activity_body()))
    }
}
#[doc(hidden)]
pub fn install_activity<Args>(
    bundle: &mut Bundle,
    source: impl ActivitySource<Args>,
) -> Result<(), String> {
    if bundle.templates.contains_key(&Region::Activity) {
        return Err("duplicate activity template".into());
    }
    let widget = source.export(bundle)?;
    bundle
        .templates
        .insert(Region::Activity, widget.export(Region::Activity)?);
    Ok(())
}
