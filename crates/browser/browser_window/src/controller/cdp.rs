//! The window selects the tab and queues its operations. DevTools owns
//! the attachment and the mapping from protocol inputs to these operations.
use super::{protocol::Command, tab::Tab, viewport::ResizeRequest};
use browser_devtools::{
    CdpChannel, CdpError, CdpEvent, CdpTarget, InspectedWindow, InspectionHost, TargetInfo,
};
use std::sync::mpsc;
use window_compositor::{FrameMailbox, Viewport};

#[derive(Clone)]
pub struct CdpEndpoint {
    window: InspectedWindow,
    #[cfg(feature = "devtools-panel")]
    pub(super) commands: mpsc::Sender<Command>,
}

impl CdpEndpoint {
    pub(crate) fn new<P>(
        commands: mpsc::Sender<Command>,
        viewport: Viewport,
        mailbox: Option<FrameMailbox>,
        tab: &Tab<P>,
        address: &str,
        toolbar: bool,
    ) -> Self {
        let info = TargetInfo {
            id: tab.id,
            url: address.into(),
            title: tab.status().title.clone(),
        };
        Self {
            #[cfg(feature = "devtools-panel")]
            commands: commands.clone(),
            window: InspectedWindow::new(
                move |id, action| {
                    commands
                        .send(Command::ForTab(id, Box::new(action.into())))
                        .map_err(|_| "Window closed")
                },
                viewport,
                mailbox,
                info,
                &tab.inspector,
                toolbar,
            ),
        }
    }

    pub(super) fn update<P>(&self, tab: &Tab<P>) {
        let status = tab.status();
        self.window
            .update(tab.id, &status.title, &status.location, &tab.inspector);
    }

    pub(super) fn page_error(&self, error: serde_json::Value) {
        self.window.page_error(error);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_sampling_profiler(
        mut self,
        handler: browser_devtools::SamplingProfilerHandler,
    ) -> Self {
        self.window = self.window.with_sampling_profiler(handler);
        self
    }

    pub fn active_target(&self) -> Result<TargetInfo, CdpError> {
        self.window.active_target()
    }

    pub fn set_cdp_backend(&self, factory: Option<fn() -> InspectionHost>) {
        self.window.set_cdp_backend(factory);
    }

    #[cfg(feature = "devtools-panel")]
    pub(super) fn has_cdp_backend(&self) -> bool {
        self.window.has_cdp_backend()
    }

    pub fn get_cdp(
        &self,
        target: CdpTarget,
        on_event: impl FnMut(CdpEvent) + Send + 'static,
    ) -> Result<CdpChannel, CdpError> {
        self.window.get_cdp(target, on_event)
    }
}

impl From<browser_devtools::Command> for Command {
    fn from(action: browser_devtools::Command) -> Self {
        use browser_devtools::Command as Action;
        match action {
            Action::Navigate(url) => Self::Navigate(url),
            Action::Reload => Self::Reload,
            Action::Resize(viewport, at) => Self::Resize(ResizeRequest::new(viewport, at)),
            Action::Pick(picker) => Self::Pick(picker),
            Action::Highlight(highlight) => Self::Highlight(highlight),
            Action::Input(event, at) => Self::Input(event, at),
            Action::Wheel(sample) => Self::Wheel(sample),
            Action::Inspect(request) => Self::Inspect(request),
            Action::CopyOutput {
                expected_viewport,
                target,
                reply,
            } => Self::CopyOutput {
                expected_viewport,
                target,
                reply,
            },
        }
    }
}
