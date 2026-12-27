//! Portable screen selection. The gateway and the target enforce the grant.
//! The client may narrow it, never redirect a detached display or upgrade a preview.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

mod playback;
pub use playback::{CloudScreenPlan, ScreenRecovery};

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

/// A new display request may reach the Server before the old capture has
/// relinquished its seat. Only a pinned display gets two short retries.
pub fn display_retry_delay_ms(pinned: bool, attempt: u32) -> Option<u32> {
    match (pinned, attempt) {
        (true, 0) => Some(450),
        (true, 1) => Some(900),
        _ => None,
    }
}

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
    preview_ids: Vec<String>,
}

/// A validated primary subscription can sponsor a bounded set of read-only
/// secondary displays. No ticket or control authority travels with this list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreviewGroup {
    pub id: String,
    pub display: String,
    pub previews: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScreenAdmission {
    pub control: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<PreviewGroup>,
}

impl ScreenSelection {
    /// Old gateways have no group. Ignore malformed subscription IDs and never
    /// create a group from a secondary or a receipt missing its primary display.
    pub fn admit(&self, receipt: &Value) -> Result<ScreenAdmission, SelectionError> {
        let control = self.confirm(receipt)?;
        let group = receipt["subscription"]
            .as_str()
            .filter(|id| {
                !self.preview_ids.is_empty()
                    && !self.preview
                    && receipt["display"].as_str() == Some(self.display.as_str())
                    && uuid::Uuid::parse_str(id).is_ok_and(|token| !token.is_nil())
            })
            .map(|id| PreviewGroup {
                id: id.to_owned(),
                display: self.display.clone(),
                previews: self.preview_ids.clone(),
            });
        Ok(ScreenAdmission { control, group })
    }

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
        let limit = if preview { 1 } else { limit };
        let preview_ids = self
            .displays
            .iter()
            .filter(|item| item.id != display.id)
            .take(limit - 1)
            .map(|item| item.id.clone())
            .collect();
        Ok(ScreenSelection {
            display: display.id.clone(),
            control: self.control && allow_control && !preview,
            limit,
            preview_ids,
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

#[cfg(not(target_arch = "wasm32"))]
mod session;
#[cfg(not(target_arch = "wasm32"))]
pub use session::{
    ScreenFailure, ScreenPort, ScreenPreview, ScreenRejection, ScreenSession, ScreenTarget,
};
#[cfg(not(target_arch = "wasm32"))]
pub use po_transport::screen::{ConnectedScreen, IceServerSpec};

#[cfg(test)]
#[path = "../../../../tests/regression/screen/unit/po_client/application/screen/mod.rs"]
mod unit_tests;
