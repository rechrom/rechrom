//! The embedded DevTools client uses the same window mounts and local CDP
//! channels as a host. Its inspected target is independent of its own PageId.
use crate::{
    chrome::browser_host::{BrowserMessage, Input},
    engine::Command,
    mount::Request,
    Application, CdpEndpoint, CdpError, CdpEvent, CdpTarget, MountedPage, PageId, PageOptions,
};
use std::sync::Arc;

/// The request belongs to this window. Closing or switching tabs invalidates
/// its reply, but installed assets remain available on the next toggle.
#[derive(Default)]
pub(crate) struct Panel {
    page: Option<MountedPage>,
    client: Option<Arc<str>>,
    pending: Option<u64>,
    loading: bool,
    serial: u64,
}

fn notify(toolbar: &crate::page_runtime::Handle, kind: &str, payload: String) {
    toolbar.send(crate::page_runtime::Command::BrowserHost(Input::Send(
        BrowserMessage {
            kind: kind.into(),
            payload,
        },
    )));
}

impl Panel {
    // Asset installation can finish well before the first embedded frame.
    pub fn sync_loading(
        &mut self,
        toolbar: &crate::page_runtime::Handle,
        visible: impl FnOnce(PageId) -> bool,
    ) {
        let loading =
            self.pending.is_some() || self.page.as_ref().is_some_and(|page| !visible(page.id()));
        if self.loading != loading {
            self.loading = loading;
            notify(toolbar, "devtools.loading", loading.to_string());
        }
    }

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
        self.pending = None;
        if !ready {
            return Ok(());
        }
        if !self.installed(endpoint) {
            return Err(CdpError::NotReady);
        }
        self.open(endpoint)
    }

    pub fn toggle(
        &mut self,
        endpoint: &CdpEndpoint,
        toolbar: &crate::page_runtime::Handle,
    ) -> Result<(), CdpError> {
        if self.loading {
            return Ok(());
        }
        if self.page.is_some() {
            self.close();
            return Ok(());
        }
        if !self.installed(endpoint) {
            self.serial += 1;
            self.pending = Some(self.serial);
            notify(toolbar, "devtools.open", self.serial.to_string());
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
    let mut options = PageOptions::new(html).with_title("DevTools").on_action(move |control| {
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
