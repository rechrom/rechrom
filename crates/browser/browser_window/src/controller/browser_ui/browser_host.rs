//! A capability of the trusted browser document. Its native script owns the
//! subscriptions. Tab and mounted-page Windows never receive this object.
use super::idl::BrowserHostImpl;
use crate::controller::TOOLBAR;
use crate::controller::page::{Event, EventSink};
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

pub(crate) enum Input {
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
        (self.events)(
            TOOLBAR,
            Event::BrowserMessage(BrowserMessage {
                kind: r#type.ToText(),
                payload: payload.ToText(),
            }),
        );
        Ok(())
    }
}
