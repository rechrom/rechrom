//! The embedded DevTools client uses the same window mounts and local CDP
//! channels as a host. Its inspected target is independent of its own PageId.
use crate::{
    engine::Command, mount::Request, Application, CdpEndpoint, CdpError, CdpEvent, CdpTarget,
    MountedPage, PageId, PageOptions,
};
use std::sync::Arc;

pub struct DevTools {
    endpoint: CdpEndpoint,
    panel: Option<MountedPage>,
}
impl DevTools {
    pub fn new(app: &Application) -> Result<Self, CdpError> {
        Ok(Self {
            endpoint: app.tools_endpoint()?,
            panel: None,
        })
    }
    pub fn open(&mut self) -> Result<(), CdpError> {
        self.panel = Some(open(&self.endpoint)?);
        Ok(())
    }
    pub fn close(&mut self) {
        self.panel = None;
    }
}

// Only this page receives the inspector connection. Its JavaScript sends
// complete protocol messages over the per-document native listener.
pub(crate) fn open(endpoint: &CdpEndpoint) -> Result<MountedPage, CdpError> {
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
    let html = devtools_client::document();
    let mut options = PageOptions::new(html).on_action(move |control| {
        if control == "close" {
            let _ = sender.send(Command::Page(Request::Close(id)));
        }
    });
    let sender = endpoint.commands.clone();
    options.host = Some(Arc::new(move |message| {
        if let Err(error) = channel.send(message.to_owned()) {
            let request = serde_json::from_str::<serde_json::Value>(message).unwrap_or_default();
            let reply = serde_json::json!({"id": request["id"], "error": {"code":-32000, "message":error.to_string()}});
            let _ = sender.send(Command::Page(Request::Message(id, reply.to_string())));
        }
    }));
    let page =
        MountedPage::create(&endpoint.commands, id, options).map_err(|_| CdpError::Closed)?;
    page.show_in("sidebar").map_err(|_| CdpError::Closed)?;
    Ok(page)
}
