//! Cross-platform embedded WebView lifecycle and backend capability descriptors.
//!
//! Native backends differ in whether child WebView creation completes
//! synchronously (`WKWebView`) or asynchronously via OS callbacks (Windows
//! WebView2 COM). Modeling the lifecycle explicitly keeps upper layers free of
//! re-entrant event-loop workarounds while exposing uniform capabilities.

/// Lifecycle phase of a [`super::WebHost`]'s underlying native engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecyclePhase {
    /// Native engine creation is in progress asynchronously; bounds,
    /// visibility, scripts, and captures are buffered and flushed on `Ready`.
    Mounting,
    /// Native engine is live and accepting immediate operations.
    Ready,
    /// Native engine failed to initialize or was evicted/dropped.
    Failed,
}

/// Static capabilities advertised by the active platform WebView backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackendCapabilities {
    /// Whether this target OS supports an embedded native WebView.
    pub supported: bool,
    /// Whether floating overlays can be punched out via rounded masks without
    /// hiding the entire embedded view (`CAShapeLayer` on macOS).
    pub cutouts: bool,
    /// Whether the backend supports native asynchronous PNG frame capture.
    pub native_capture: bool,
}
