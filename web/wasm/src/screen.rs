//! Display selection and the receipt that can only narrow its input grant.
use po_client::application::screen::{ScreenCapabilities, ScreenSelection, SelectionError};
use serde_json::Value;
use wasm_bindgen::prelude::*;

fn signal_error(error: SelectionError) -> JsError {
    JsError::new(match error {
        SelectionError::NoDesktop => "no_desktop",
        SelectionError::Disabled => "disabled",
    })
}

#[wasm_bindgen]
pub struct DisplaySelection(ScreenSelection);

#[wasm_bindgen]
impl DisplaySelection {
    #[wasm_bindgen(constructor)]
    pub fn new(
        hello: &str,
        display: Option<String>,
        control: bool,
        preview: bool,
    ) -> Result<Self, JsError> {
        let message: Value = serde_json::from_str(hello)?;
        let max = message["max_displays"].as_u64();
        let caps: ScreenCapabilities =
            serde_json::from_value(message).map_err(|_| signal_error(SelectionError::NoDesktop))?;
        caps.choose(display.as_deref(), max, control, preview)
            .map(Self)
            .map_err(signal_error)
    }

    #[wasm_bindgen(getter)]
    pub fn display(&self) -> String {
        self.0.display.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn limit(&self) -> usize {
        self.0.limit
    }

    #[wasm_bindgen(getter)]
    pub fn control(&self) -> bool {
        self.0.control
    }

    pub fn confirm_session(&self, receipt: &str) -> Result<String, JsError> {
        let grant = self
            .0
            .admit(&serde_json::from_str(receipt)?)
            .map_err(signal_error)?;
        Ok(serde_json::to_string(&grant)?)
    }
}

/// A validated inventory can be shown for reselection after a hot unplug,
/// even if the specifically pinned display has disappeared.
#[wasm_bindgen]
pub fn screen_inventory(hello: &str) -> Result<String, JsError> {
    let capabilities: ScreenCapabilities =
        serde_json::from_str(hello).map_err(|_| signal_error(SelectionError::NoDesktop))?;
    capabilities.validate().map_err(signal_error)?;
    Ok(serde_json::to_string(&capabilities.displays)?)
}

/// A zero delay means the user must explicitly try again.
#[wasm_bindgen]
pub fn display_retry_delay_ms(pinned: bool, attempt: u32) -> u32 {
    po_client::application::screen::display_retry_delay_ms(pinned, attempt).unwrap_or(0)
}

/// Retain only the last transport decision between calls. Credentials stay in
/// the browser adapter, and every new attempt must request its own admission.
#[wasm_bindgen]
#[derive(Default)]
pub struct ScreenRecovery {
    state: po_client::application::screen::ScreenRecovery,
    plan: Option<po_client::application::screen::CloudScreenPlan>,
}

#[wasm_bindgen]
impl ScreenRecovery {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn transport(&mut self, offer: &str, webrtc_ready: bool) -> Result<String, JsError> {
        use po_client::application::screen::CloudScreenPlan;
        self.plan = CloudScreenPlan::choose(
            &serde_json::from_str(offer)?,
            webrtc_ready && self.state.prefer_webrtc(),
        );
        match self.plan {
            Some(CloudScreenPlan::WebRtc { .. }) => Ok("webrtc".to_owned()),
            Some(CloudScreenPlan::Rfb) => Ok("rfb".to_owned()),
            None => Err(JsError::new("unsupported_screen_transport")),
        }
    }

    pub fn after_loss(&mut self, presented: bool) -> Option<u32> {
        self.state.after_loss(presented, self.plan.take())
    }
}
