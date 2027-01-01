//! The attachment owns the CDP agent state. The selected target only
//! supplies access to a window and its document owner.
use crate::{CDPBackend, DocumentCommand, ScreenshotTarget};
pub use browser_inspection::TargetAction;
use serde_json::Value;
use std::sync::Arc;

/// Local targets lend the backend a completed surface. A remote provider
/// can transfer a compressed frame without copying a full surface twice.
pub enum Screenshot {
    Frame(crate::Frame),
    Png(Vec<u8>),
}

// Kept: inspected target delegate, impl in browser_devtools and the WASI reactor.
pub trait Target: Send + Sync + 'static {
    fn apply(&self, action: TargetAction) -> Result<(), String>;
    fn inspect(&self, command: DocumentCommand) -> Result<Value, String>;
    fn origin(&self, url: &str) -> Option<String>;
    fn readback(&self, surface: ScreenshotTarget) -> Result<Screenshot, String>;
    fn supports_screencast(&self) -> bool {
        false
    }
    fn tracing(&self) -> Option<Arc<dyn crate::TraceBackend>> {
        None
    }
    fn profiler(&self) -> Option<crate::SamplingProfilerHandler> {
        None
    }
    fn reports(&self) -> Option<crate::ReportHandler> {
        None
    }
}

impl CDPBackend {
    pub fn new(target: impl Target) -> Self {
        Self::default().with_target(target)
    }

    /// Install a target on the backend selected by the application. The
    /// inspector is also usable independently by document-only embedders.
    pub fn with_target(mut self, target: impl Target) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        if target.supports_screencast() {
            self.screencast_handler = Some(crate::screencast::handler());
        }
        self.tracing = target.tracing().or(self.tracing);
        self.sampling_profiler_handler = target.profiler().or(self.sampling_profiler_handler);
        self.report = target.reports().or(self.report);
        let target = Arc::new(target);
        self.target = Some(target.clone());
        self.inspect = Some(Arc::new(move |command| target.inspect(command)));
        self
    }

    pub(crate) fn screenshot(&self, target_id: u64) -> Result<Vec<u8>, String> {
        let surface = match target_id {
            1 => ScreenshotTarget::Page,
            2 => ScreenshotTarget::Toolbar,
            3 => ScreenshotTarget::Root,
            _ => {
                return Err(
                    "target_id must be 1 (page), 2 (browser toolbar), or 3 (browser root)".into(),
                )
            }
        };
        match self.target()?.readback(surface)? {
            Screenshot::Frame(frame) => {
                #[cfg(all(feature = "browser-tracing", not(target_arch = "wasm32")))]
                let _encode = browser_tracing::span("devtools", "Screenshot.Encode");
                frame.into_png()
            }
            Screenshot::Png(bytes) => Ok(bytes),
        }
    }

    pub(crate) fn target(&self) -> Result<&Arc<dyn Target>, String> {
        self.target
            .as_ref()
            .ok_or_else(|| "No browser target".into())
    }

    pub(crate) fn apply(&self, action: TargetAction) -> Result<(), String> {
        self.target()?.apply(action)
    }
}
