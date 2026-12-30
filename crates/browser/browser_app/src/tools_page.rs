//! The embedded DevTools client uses the same window mounts and local CDP
//! channels as a host. Its inspected target is independent of its own PageId.
use crate::{
    engine::Command, mount::Request, Application, CdpEndpoint, CdpError, CdpEvent, CdpTarget,
    MountedPage, PageId, PageOptions,
};
use std::sync::Arc;

/// The request belongs to this window. Closing or switching tabs invalidates
/// its reply, but installed assets remain available on the next toggle.
#[derive(Default)]
pub(crate) struct Panel {
    page: Option<MountedPage>,
    client: Option<Arc<str>>,
    pending: Option<u64>,
    serial: u64,
}

impl Panel {
    pub fn close(&mut self) {
        self.pending = None;
        self.page = None;
    }

    pub fn closed(&mut self, id: PageId) {
        if self.page.as_ref().is_some_and(|p| p.id() == id) {
            self.close();
        }
    }

    pub fn set_client(&mut self, html: Arc<str>) {
        self.client = Some(html);
    }

    fn installed(&self, endpoint: &CdpEndpoint) -> bool {
        (self.client.is_some() || cfg!(feature = "devtools-ui")) && endpoint.has_cdp_backend()
    }

    pub fn reply(
        &mut self,
        request: u64,
        ready: bool,
        endpoint: &CdpEndpoint,
    ) -> Result<(), CdpError> {
        if self.pending != Some(request) {
            return Ok(());
        }
        if !ready {
            self.pending = None;
            return Ok(());
        }
        if !self.installed(endpoint) {
            return Ok(());
        }
        self.pending = None;
        self.open(endpoint)
    }

    pub fn toggle(
        &mut self,
        endpoint: &CdpEndpoint,
        toolbar: &crate::page_runtime::Handle,
    ) -> Result<(), CdpError> {
        if self.page.is_some() || self.pending.is_some() {
            self.close();
            return Ok(());
        }
        if !self.installed(endpoint) {
            self.serial += 1;
            self.pending = Some(self.serial);
            toolbar.send(crate::page_runtime::Command::BrowserHost(
                crate::chrome::browser_host::Input::RequestDevTools(self.serial),
            ));
            return Ok(());
        }
        self.open(endpoint)
    }

    fn open(&mut self, endpoint: &CdpEndpoint) -> Result<(), CdpError> {
        let html = match &self.client {
            Some(html) => html.to_string(),
            #[cfg(feature = "devtools-ui")]
            None => devtools_client::document(),
            #[cfg(not(feature = "devtools-ui"))]
            None => return Err(CdpError::NotReady),
        };
        self.page = Some(open(endpoint, html)?);
        Ok(())
    }
}

impl Application {
    /// Install the trusted panel document. Installation never opens the
    /// panel. The host replies separately after both resources are ready.
    pub fn set_devtools_client(&self, html: String) -> Result<(), CdpError> {
        self.page_commands()
            .map_err(|_| CdpError::NotReady)?
            .send(Command::DevToolsClient(Arc::from(html)))
            .map_err(|_| CdpError::Closed)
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
        self.panel = Some(open(&self.endpoint, devtools_client::document())?);
        Ok(())
    }
    pub fn close(&mut self) {
        self.panel = None;
    }
}

// Only this page receives the inspector connection. Its JavaScript sends
// complete protocol messages over the per-document native listener.
fn open(endpoint: &CdpEndpoint, html: String) -> Result<MountedPage, CdpError> {
    let owner = endpoint.active_target()?.id;
    let id = PageId::new();
    let sender = endpoint.commands.clone();
    let channel = endpoint.get_cdp(CdpTarget::Id(owner), move |event| {
        let request = match event {
            CdpEvent::Message(text) => Request::Message(id, text),
            CdpEvent::Attached(_) => return,
            CdpEvent::Closed => Request::Close(id),
        };
        let _ = sender.send(Command::Page(request));
    })?;
    let sender = endpoint.commands.clone();
    let mut options = PageOptions::new(html).on_action(move |control| {
        if control == "close" {
            let _ = sender.send(Command::Page(Request::Close(id)));
        }
    });
    let sender = endpoint.commands.clone();
    options.host = Some(Arc::new(move |message| {
        if let Err(error) = channel.send(message.to_owned()) {
            let _ = sender.send(Command::Page(Request::Message(
                id,
                error.reply_for(message),
            )));
        }
    }));
    let page =
        MountedPage::create(&endpoint.commands, id, options).map_err(|_| CdpError::Closed)?;
    page.show_in("sidebar").map_err(|_| CdpError::Closed)?;
    Ok(page)
}
