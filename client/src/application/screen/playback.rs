//! One transport decision and one bounded recovery budget across all viewers.
//! No tickets, ICE credentials or platform decoder handles enter this state.
use serde_json::Value;

const RECONNECTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudScreenPlan {
    WebRtc { allow_rfb: bool },
    Rfb,
}

impl CloudScreenPlan {
    /// A legacy Cloud Computer may advertise only `transport: vnc`. If it
    /// also sends an explicit list, an unlisted protocol is never selected.
    pub fn choose(offer: &Value, webrtc_ready: bool) -> Option<Self> {
        if offer["ticket_protocol_prefix"] != "puppyone.screen.ticket." {
            return None;
        }
        let list = match offer.get("transports") {
            Some(value) => Some(value.as_array()?),
            None => None,
        };
        let rfb = offer["protocol"] == "puppyone.screen.v1"
            && offer["transport"] == "vnc"
            && list.is_none_or(|items| items.iter().any(|t| t == "vnc"));
        if webrtc_ready
            && offer["signal_protocol"] == "puppyone.screen.signal.v1"
            && list.is_some_and(|items| items.iter().any(|t| t == "webrtc"))
        {
            return Some(Self::WebRtc { allow_rfb: rfb });
        }
        rfb.then_some(Self::Rfb)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ScreenRecovery {
    retries: u32,
    rfb_only: bool,
}

impl ScreenRecovery {
    pub fn prefer_webrtc(&self) -> bool {
        !self.rfb_only
    }

    /// Call only on transport loss, never on denial, cancellation or logout.
    /// Zero means a fresh RFB ticket immediately. Positive values are the
    /// bounded retry number, so platforms may schedule their own delay.
    /// A handshake, a resize and a retained picture do not reset this budget.
    pub fn after_loss(&mut self, presented: bool, plan: Option<CloudScreenPlan>) -> Option<u32> {
        if presented {
            *self = Self::default();
        } else {
            match plan {
                Some(CloudScreenPlan::WebRtc { allow_rfb: true }) if !self.rfb_only => {
                    self.rfb_only = true;
                    return Some(0);
                }
                Some(CloudScreenPlan::Rfb) => self.rfb_only = true,
                _ => {}
            }
        }
        if self.retries == RECONNECTS {
            return None;
        }
        self.retries += 1;
        Some(self.retries)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/screen/unit/po_client/application/screen/playback.rs"]
mod unit_tests;
