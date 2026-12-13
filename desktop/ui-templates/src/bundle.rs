//! v2 stores the complete node snapshot in one manifest. JPEGs are bound by digest.
use crate::{
    package::{MAX_VIEWS, valid_id},
    sidebar::View,
    surface::{Layout, Region},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const LIMIT: usize = 256 * 1024;
pub const IMAGE_LIMIT: usize = 2 * crate::package::MAX_WALLPAPER_BYTES;

#[derive(Serialize, Deserialize, Debug, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub schema_version: u8,
    pub id: String,
    #[serde(default)]
    pub templates: BTreeMap<Region, Layout>,
    #[serde(default)]
    pub panels: BTreeMap<String, Layout>,
    #[serde(default)]
    pub sidebar: BTreeMap<String, View>,
    #[serde(default)]
    pub images: BTreeMap<String, String>,
}
impl Bundle {
    pub fn image_areas(&self) -> BTreeSet<&'static str> {
        let mut areas = BTreeSet::new();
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
        if b.schema_version != 2
            || b.id != id
            || !valid_id(id)
            || b.templates.contains_key(&Region::Panel)
            || b.panels.len() > MAX_VIEWS
            || b.sidebar.len() > MAX_VIEWS
            || b.templates.is_empty() && b.panels.is_empty() && b.sidebar.is_empty()
        {
            return Err("invalid bundle version, id, template or count".into());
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
        Ok(b)
    }
}
