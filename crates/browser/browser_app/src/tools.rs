use crate::{Application, CdpError};
#[cfg(feature = "devtools-ui")]
use crate::{CdpEndpoint, MountedPage};

impl Application {
    /// Install the trusted panel document. Installation never opens the
    /// panel. The host replies separately after both resources are ready.
    pub fn set_devtools_client(&self, html: String) -> Result<(), CdpError> {
        self.attached_window()
            .map_err(|_| CdpError::NotReady)?
            .set_devtools_client(html)
    }
}

#[cfg(feature = "devtools-ui")]
pub struct DevTools {
    endpoint: CdpEndpoint,
    panel: Option<MountedPage>,
}
#[cfg(feature = "devtools-ui")]
impl DevTools {
    pub fn new(app: &Application) -> Result<Self, CdpError> {
        Ok(Self {
            endpoint: app.tools_endpoint()?,
            panel: None,
        })
    }
    pub fn open(&mut self) -> Result<(), CdpError> {
        self.panel = Some(browser_window::open_devtools(
            &self.endpoint,
            devtools_client::document(),
        )?);
        Ok(())
    }
    pub fn close(&mut self) {
        self.panel = None;
    }
}
