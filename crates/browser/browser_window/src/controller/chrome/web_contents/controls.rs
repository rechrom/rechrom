//! The browser Page's built-in script. Only the embedder supplies the
//! HTMLWebContentsElement capability. Never expose it on a content Window.
use super::{idl::HTMLWebContentsElementImpl, Action, WebContentsElement};
use crate::controller::{chrome::browser_host::Window, views::MenuKind};
use browser::native::Event;
use std::{io, rc::Rc};
use webapi_bindings::idl::{DOMString, IDLResult};

pub(super) fn bind(
    contents: Rc<WebContentsElement>,
) -> impl FnOnce(&browser::native::Window) -> io::Result<()> {
    move |native| {
        let mut host = super::browser_host::BrowserHost::new(contents.events.clone());
        install(Window { native, browser_host: &mut host }, &contents)?;
        contents.script.replace(Some(super::ControlsScript { host, panel: Default::default() }));
        Ok(())
    }
}

fn install(
    window: Window<'_>,
    contents: &Rc<WebContentsElement>,
) -> io::Result<()> {
    #[cfg(feature = "devtools-panel")]
    {
        let events = contents.events.clone();
        window.browser_host.on_message(move |message| {
            let ready = match message.kind.as_str() {
                "devtools.toggle" => {
                    events(
                        crate::controller::TOOLBAR,
                        crate::controller::page::Event::Chrome(Action::ToggleDevTools),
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
    // The tab strip and panel can replace their buttons without rebinding.
    let address = required("address")?;
    let root = contents.clone();
    required("chrome")?.add_event_listener("click", move |event| {
        activate(event, &root).expect("infallible browser control");
    })?;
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
    let Some(button) = event.closest_html_element("button").and_then(|button| button.id()) else {
        // A tap may have no mouse press. Include the address field's padding
        // and the tab's title and icon, but let nested buttons win.
        if let Some(id) = event.closest_html_element("div").and_then(|node| node.id()) {
            if id == "omnibox" {
                contents.activate(Action::FocusAddress);
            } else if let Some(id) = id.strip_prefix("tab-").and_then(|s| s.parse().ok()) {
                contents.activate(Action::TabPressed(id));
            }
        }
        return Ok(());
    };
    match button.strip_prefix("panel-").unwrap_or(&button) {
        "back" => contents.goBack()?,
        "forward" => contents.goForward()?,
        "reload" if contents.isLoading()? => contents.stop()?,
        "reload" => contents.reload()?,
        "home" => contents.navigate(DOMString::Text("about:home".into()))?,
        "menu" => contents.activate(Action::Menu(MenuKind::Browser)),
        "tabsearch" => contents.activate(Action::Menu(MenuKind::Tabs)),
        "site" => contents.activate(Action::Menu(MenuKind::Site)),
        "cancel" => contents.activate(Action::CancelEdit),
        "clear" => contents.activate(Action::ClearAddress),
        "shade" | "info" => contents.activate(Action::Dismiss),
        "newtab" => contents.activate(Action::NewTab),
        "close" => contents.activate(Action::CloseActiveTab),
        #[cfg(feature = "devtools-panel")]
        "devtools" => contents.activate(Action::ToggleDevTools),
        id => {
            let Some((action, id)) = id.split_once('-') else { return Ok(()) };
            let Ok(id) = id.parse() else { return Ok(()) };
            contents.activate(match action {
                "activate" => Action::TabPressed(id),
                "close" => Action::TabCloseRequested(id),
                _ => return Ok(()),
            });
        }
    }
    event.prevent_default();
    Ok(())
}
