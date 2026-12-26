//! Portable screen selection. The gateway and the target enforce the grant.
//! The client may narrow it, never redirect a detached display or upgrade a preview.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Default, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DisplayInfo {
    pub id: String,
}
#[derive(Clone, Default, Debug, Deserialize, Serialize)]
pub struct ScreenCapabilities {
    pub displays: Vec<DisplayInfo>,
    #[serde(default)]
    pub control: bool,
}

/// The number of attached monitors is independent from the number of
/// concurrently subscribed streams. A primary consumes one stream.
pub const MAX_DISPLAYS: usize = 64;
pub const MAX_STREAMS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionError {
    NoDesktop,
    Disabled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenSelection {
    pub display: String,
    pub control: bool,
    pub limit: usize,
    preview: bool,
}

impl ScreenSelection {
    /// Legacy peers may omit display on a primary. A preview must always
    /// carry an explicit denial of input in the authenticated receipt.
    pub fn confirm(&self, receipt: &Value) -> Result<bool, SelectionError> {
        if receipt
            .get("display")
            .is_some_and(|id| id.as_str() != Some(&self.display))
        {
            return Err(SelectionError::NoDesktop);
        }
        if self.preview && receipt["control"] != false {
            return Err(SelectionError::Disabled);
        }
        Ok(self.control
            && !self.preview
            && receipt.get("control").is_none_or(|grant| grant == true))
    }
}

impl ScreenCapabilities {
    pub fn validate(&self) -> Result<(), SelectionError> {
        let mut ids = HashSet::new();
        if !(1..=MAX_DISPLAYS).contains(&self.displays.len())
            || self
                .displays
                .iter()
                .any(|d| d.id.trim().is_empty() || d.id.chars().count() > 256 || !ids.insert(&d.id))
        {
            return Err(SelectionError::NoDesktop);
        }
        Ok(())
    }

    pub fn choose(
        &self,
        requested: Option<&str>,
        max_streams: Option<u64>,
        allow_control: bool,
        preview: bool,
    ) -> Result<ScreenSelection, SelectionError> {
        self.validate()?;
        let display = self.select(requested).ok_or(SelectionError::NoDesktop)?;
        let limit = (max_streams.unwrap_or(1).clamp(1, MAX_STREAMS as u64) as usize)
            .min(self.displays.len());
        if preview && (limit < 2 || requested.is_none()) {
            return Err(SelectionError::Disabled);
        }
        Ok(ScreenSelection {
            display: display.id.clone(),
            control: self.control && allow_control && !preview,
            limit: if preview { 1 } else { limit },
            preview,
        })
    }

    pub fn select(&self, id: Option<&str>) -> Option<&DisplayInfo> {
        let requested = id.unwrap_or(&self.displays.first()?.id);
        let mut matching = self
            .displays
            .iter()
            .filter(|d| !requested.trim().is_empty() && d.id == requested);
        let selected = matching.next()?;
        matching.next().is_none().then_some(selected)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/screen/unit/po_client/application/screen/mod.rs"]
mod unit_tests;
