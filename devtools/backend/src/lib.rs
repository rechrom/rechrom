//! Transport-independent Chrome DevTools Protocol sessions and agents.
//! Each attachment binds a target once. The backend owns protocol capabilities.
//! Engine handles stay on their owner thread.
mod agents;
mod channel;
mod probes;
mod target;
#[cfg(not(target_arch = "wasm32"))]
mod screencast;
pub use target::{Target, TargetAction, Screenshot};
pub use browser_inspection::capture::Frame;
#[cfg(not(target_arch = "wasm32"))]
pub use screencast::capture as capture_frame;
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
mod wasm;
pub use agents::*;
pub use channel::{CdpChannel, CdpError, CdpEvent, CdpTarget, Reply, TargetInfo};
pub use probes::Domain;
use serde_json::Value;
use std::sync::{Arc, Mutex};

const MAX_BODY: usize = 64 * 1024;

/// CDP entry point for a single attachment. Supply the services of the
/// inspected target, then call [`Self::attach`] to start the session.
/// Attaching another window cannot redirect a live channel.
#[derive(Default)]
pub struct CDPBackend {
    pub tracing: Option<Arc<dyn TraceBackend>>,
    pub report: Option<ReportHandler>,
    pub target: Option<Arc<dyn Target>>,
    pub inspect: Option<InspectHandler>,
    pub screencast_handler: Option<ScreencastHandler>,
    pub sampling_profiler_handler: Option<SamplingProfilerHandler>,
}

/// State shared by an inspected tab and its document sequence.
#[derive(Default)]
pub struct Inspector {
    last_page_error: Mutex<Option<Value>>,
    probes: probes::Probes,
    network: Mutex<std::sync::Weak<Mutex<NetworkStore>>>,
    frames: Mutex<Vec<(FrameInfo, u64)>>,
    file_chooser_state: Mutex<FileChooserState>,
    new_document_scripts: Mutex<NewDocumentScripts>,
    permission_override_state: Mutex<PermissionOverrideState>,
    color_chooser_state: Mutex<ColorChooserState>,
    active_touch_points: Mutex<Vec<TouchPointInjection>>,
}

impl Inspector {
    /// Retain the most recent terminal Page producer failure for local diagnostics.
    ///
    /// PageError delivery remains owned by the embedding. The DevTools transport
    /// only keeps the already-serialized value so a failure that predates tracing
    /// is still inspectable through `Performance.status`.
    pub fn report_page_error(&self, error: Value) {
        *self.last_page_error.lock().unwrap() = Some(error);
    }
}
