//! The browser Page's built-in script. Only the embedder supplies the
//! HTMLWebContentsElement capability. Never expose it on a content Window.
use super::{idl::HTMLWebContentsElementImpl, WebContentsElement};
use crate::controller::chrome::browser_host::Window;
use browser::native::Event;
use std::{io, rc::Rc};
use webapi_bindings::idl::{DOMString, IDLResult};

pub(super) fn bind(
    contents: Rc<WebContentsElement>,
) -> impl FnOnce(&browser::native::Window) -> io::Result<()> {
    move |native| {
        let mut host = super::browser_host::BrowserHost::new(contents.events.clone());
        let mut panel = super::PanelEvents::default();
        install(Window { native, browser_host: &mut host }, &contents, &mut panel)?;
        contents.script.replace(Some(super::ControlsScript { host, panel }));
        Ok(())
    }
}

fn install(
    window: Window<'_>,
    contents: &Rc<WebContentsElement>,
    panel_events: &mut super::PanelEvents,
) -> io::Result<()> {
    #[cfg(feature = "devtools-panel")]
    {
        let events = contents.events.clone();
        window.browser_host.on_message(move |message| {
            let ready = match message.kind.as_str() {
                "devtools.toggle" => {
                    events(
                        crate::controller::TOOLBAR,
                        crate::controller::page::Event::ControlActivated {
                            target: Some("devtools".into()),
                        },
                    );
                    return;
                }
                "devtools.ready" => true,
                "devtools.error" => false,
                _ => return,
            };
            if let Ok(request) = message.payload.parse::<u64>() {
                events(
                    crate::controller::TOOLBAR,
                    crate::controller::page::Event::DevToolsReply { request, ready },
                );
            }
        });
    }
    let document = window.native.document();
    let required = |id: &str| {
        document
            .get_element_by_id(id)
            .ok_or_else(|| io::Error::other(format!("missing browser control #{id}")))
    };
    // Panel buttons can be replaced while the browser Page stays alive.
    let navigation = required("navigation")?;
    let address = required("address")?;
    let panel = document.get_element_by_id("panel");
    if panel.is_some() {
        let mut view = crate::controller::views::PanelView::default();
        panel_events.on_change(move |model| view.update(model));
    }
    for root in [Some(navigation), panel].into_iter().flatten() {
        let contents = contents.clone();
        root.add_event_listener("click", move |event| {
            activate(event, &contents).expect("infallible browser navigation");
        })?;
    }
    let contents = contents.clone();
    let input = address.clone();
    address.add_event_listener("keydown", move |event| {
        if !event.is_trusted() || event.default_prevented() {
            return;
        }
        if !event
            .keyboard_event()
            .is_some_and(|key| key.key() == "Enter" && !key.isComposing() && key.keyCode() != 229)
        {
            return;
        }
        event.prevent_default();
        if let Some(text) = input.value().filter(|text| !text.trim().is_empty()) {
            contents
                .as_ref()
                .navigate(DOMString::Text(text))
                .expect("infallible navigation");
        }
    })
}

impl crate::controller::chrome::browser_host::BrowserHost {
    pub fn dispatch(&mut self, input: crate::controller::chrome::browser_host::Input) {
        use crate::controller::chrome::browser_host::Input;
        match input {
            Input::Message(message) => self.receive(&message),
            #[cfg(feature = "devtools-panel")]
            Input::Send(message) => {
                use crate::controller::chrome::idl::BrowserHostImpl;
                self.send(DOMString::Text(message.kind), DOMString::Text(message.payload))
                    .expect("infallible browser message");
            }
        }
    }
}

fn activate(event: &Event, mut contents: &WebContentsElement) -> IDLResult<()> {
    if !event.is_trusted()
        || event.default_prevented()
        || !event.mouse_event().is_some_and(|mouse| mouse.button() == 0)
    {
        return Ok(());
    }
    let button = event
        .closest_html_element("button")
        .and_then(|button| button.id());
    match button.as_deref() {
        Some("back") => contents.goBack()?,
        Some("forward" | "panel-forward") => contents.goForward()?,
        Some("reload" | "panel-reload") => {
            if contents.isLoading()? {
                contents.stop()?;
            } else {
                contents.reload()?;
            }
        }
        Some("panel-home") => contents.navigate(DOMString::Text("about:home".into()))?,
        _ => return Ok(()),
    }
    event.prevent_default();
    Ok(())
}
