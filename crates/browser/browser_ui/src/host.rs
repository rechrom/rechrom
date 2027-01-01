//! The trusted controls own BrowserHost and its subscriptions. A mounted
//! document may be given a separate message port. Tabs receive neither.
use super::idl::BrowserHostImpl;
use crate::{controls::EventSink, Action};
use browser::page::{Page, PageHostInput};
use std::{io, rc::Rc, sync::Arc};
use webapi_bindings::idl::{DOMString, IDLResult};

/// Application messages are independent of a mounted page's CDP transport.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BrowserMessage {
    pub kind: String,
    pub payload: String,
}

pub(crate) struct Window<'a> {
    pub native: &'a browser::native::Window,
    pub browser_host: &'a mut BrowserHost,
}

pub enum Input {
    Message(BrowserMessage),
    #[cfg(feature = "devtools-panel")]
    Send(BrowserMessage),
}

pub(crate) struct BrowserHost {
    events: EventSink,
    listeners: Vec<Box<dyn Fn(&BrowserMessage)>>,
}

impl BrowserHost {
    pub fn new(events: EventSink) -> Self {
        Self {
            events,
            listeners: Vec::new(),
        }
    }

    pub fn on_message(&mut self, listener: impl Fn(&BrowserMessage) + 'static) {
        self.listeners.push(Box::new(listener));
    }

    pub fn dispatch(&mut self, input: Input) {
        match input {
            Input::Message(message) => self.receive(&message),
            #[cfg(feature = "devtools-panel")]
            Input::Send(message) => {
                self.send(DOMString::Text(message.kind), DOMString::Text(message.payload))
                    .expect("infallible browser message");
            }
        }
    }

    fn receive(&self, message: &BrowserMessage) {
        for listener in &self.listeners {
            listener(message);
        }
    }
}

impl BrowserHostImpl for BrowserHost {
    fn send(&mut self, r#type: DOMString, payload: DOMString) -> IDLResult<()> {
        (self.events)(Action::Message(BrowserMessage {
            kind: r#type.ToText(),
            payload: payload.ToText(),
        }));
        Ok(())
    }
}

/// A mounted document gets only its own message port. Readiness is posted
/// to the document queue so script is never reentered from the installer.
pub struct MountedHost(Rc<dyn Fn(u128) -> bool>);

impl MountedHost {
    pub fn new(ready: impl Fn(u128) -> bool + 'static) -> Self {
        Self(Rc::new(ready))
    }

    pub(crate) fn install(&self, page: &mut Page, host: Arc<dyn Fn(&str) + Send + Sync>) -> io::Result<bool> {
        // Never register against the initial empty document.
        if !page.HasCommittedDocument() {
            return Ok(false);
        }
        let ready = self.0.clone();
        let document = page.Query().DocumentVersion().0;
        page.Apply(PageHostInput::RegisterNativeScript("rechrom-host", move |window| {
            let port = window
                .document()
                .get_element_by_id("rechrom-message")
                .ok_or_else(|| io::Error::other("missing mounted page message port"))?;
            let input = port.clone();
            port.add_event_listener("rechrom-message", move |_| {
                if let Some(message) = input.value() {
                    host(&message);
                }
            })?;
            ready(document).then_some(()).ok_or_else(|| io::Error::other("mounted document stopped"))
        }))?;
        Ok(true)
    }

    pub fn ready(page: &mut Page, document: u128) -> io::Result<()> {
        // An intervening navigation must not expose the previous host.
        if page.Query().DocumentVersion().0 == document {
            let owner = page.memory_allocator().id().map(|id| id.to_string()).unwrap_or_default();
            page.Evaluate(&format!("globalThis.RechromHost.ready({owner})"), "browser:host-ready")?;
        }
        Ok(())
    }

    pub fn receive(&self, page: &mut Page, message: &str) -> io::Result<()> {
        let encoded = serde_json::to_string(message)?;
        page.Evaluate(&format!("globalThis.RechromHost.receive({encoded})"), "browser:host-message")?;
        Ok(())
    }
}
