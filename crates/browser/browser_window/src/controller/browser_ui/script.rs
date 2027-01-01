//! Native script for the browser Page. The embedder supplies one
//! HTMLWebContentsElement capability, scoped to this Document.
use super::{
    browser_host::{BrowserHost, Window},
    controls::Action,
    idl::HTMLWebContentsElementImpl,
    omnibox::{self, Action as Edit, OmniboxView},
    web_contents::WebContentsElement,
};
use crate::controller::{
    page::{Event as PageEvent, EventSink},
    views::{MenuKind, PanelView},
    TOOLBAR,
};
use browser::native::{Element, Event};
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
};
use webapi_bindings::idl::{DOMString, IDLResult};

pub(super) struct ControlsScript {
    pub contents: WebContentsElement,
    pub host: RefCell<Option<BrowserHost>>,
    pub panel: RefCell<PanelView>,
    pub omnibox: OmniboxView,
    pressed_tab: Cell<Option<(i16, u64)>>,
    events: EventSink,
}

impl ControlsScript {
    pub fn new(contents: WebContentsElement, events: EventSink) -> Self {
        Self {
            contents,
            host: RefCell::default(),
            panel: RefCell::default(),
            omnibox: Default::default(),
            pressed_tab: Cell::new(None),
            events,
        }
    }

    pub fn install(self: Rc<Self>, native: &browser::native::Window) -> io::Result<()> {
        let mut host = BrowserHost::new(self.events.clone());
        self.bind(Window {
            native,
            browser_host: &mut host,
        })?;
        self.host.replace(Some(host));
        Ok(())
    }

    fn activate(&self, action: Action) {
        (self.events)(TOOLBAR, PageEvent::BrowserUI(action));
    }

    fn edit(&self, action: Edit) {
        if let Some(owner) = self.omnibox.document() {
            self.activate(Action::Omnibox(owner, action));
        }
    }

    fn listen(
        self: &Rc<Self>,
        element: &Element,
        kind: &str,
        handler: impl Fn(&Self, &Event) + 'static,
    ) -> io::Result<()> {
        let script = self.clone();
        element.add_event_listener(kind, move |event| {
            if event.is_trusted() && !event.default_prevented() {
                handler(&script, event);
            }
        })
    }

    fn bind(self: &Rc<Self>, window: Window<'_>) -> io::Result<()> {
        #[cfg(feature = "devtools-panel")]
        {
            let events = self.events.clone();
            window.browser_host.on_message(move |message| {
                let ready = match message.kind.as_str() {
                    "devtools.toggle" => {
                        events(TOOLBAR, PageEvent::BrowserUI(Action::ToggleDevTools));
                        return;
                    }
                    "devtools.ready" => true,
                    "devtools.error" => false,
                    _ => return,
                };
                if let Ok(request) = message.payload.parse::<u64>() {
                    events(TOOLBAR, PageEvent::DevToolsReply { request, ready });
                }
            });
        }
        let document = window.native.document();
        let required = |id: &str| {
            document
                .get_element_by_id(id)
                .ok_or_else(|| io::Error::other(format!("missing browser control #{id}")))
        };
        let root = required("browser_ui")?;
        let address = required("address")?;
        self.bind_address(&address)?;

        // A tab or menu row can be replaced between press and release.
        // Delegate from the permanent root and retain only the tab ID.
        let input = address.clone();
        self.listen(&root, "mousedown", move |script, event| {
            script.press(event, &input);
        })?;
        let input = address.clone();
        self.listen(&root, "mousemove", move |script, event| {
            if let Some(mouse) = event.mouse_event() {
                script.omnibox.drag(&input, &mouse);
            }
        })?;
        let input = address.clone();
        self.listen(&root, "mouseup", move |script, event| {
            let Some(button) = event.mouse_event().map(|m| m.button()) else {
                return;
            };
            script.omnibox.finish_press(&input, Some(button));
            if button == 1 {
                if let Some((1, id)) = script.pressed_tab.take() {
                    event.prevent_default();
                    if tab_id(event) == Some(id) {
                        script.activate(Action::CloseTab(id));
                    }
                }
            }
        })?;
        self.listen(&root, "click", move |script, event| {
            if event.mouse_event().is_some_and(|m| m.button() == 0) {
                script
                    .click(event, &address)
                    .expect("infallible browser control");
            }
        })?;
        let document = document.clone();
        self.listen(&root, "keydown", move |script, event| {
            let target = {
                let panel = script.panel.borrow();
                let Some(menu) = panel.menu() else { return };
                let Some(key) = event.keyboard_event() else {
                    return;
                };
                if key.key() == "Escape" {
                    drop(key);
                    event.prevent_default();
                    script.activate(Action::Dismiss);
                    return;
                }
                let focused = event
                    .closest_html_element("button")
                    .and_then(|node| node.id());
                menu.focus_target(focused.as_deref(), key.key(), key.shiftKey())
            };
            if let Some(next) = target.and_then(|id| document.get_element_by_id(&id)) {
                event.prevent_default();
                next.focus();
            }
        })
    }

    fn press(&self, event: &Event, address: &Element) {
        self.pressed_tab.set(None);
        let Some(mouse) = event.mouse_event() else {
            return;
        };
        if event.closest_html_element("input").is_some() {
            self.omnibox.press(address, &mouse);
            return;
        }
        let button = mouse.button();
        drop(mouse);
        let tab = tab_id(event);
        let on_button = event.closest_html_element("button").is_some();
        // Retain editor focus on toolbar presses and suppress PRIMARY
        // paste on a middle press (chrome/browser/ui/views/tabs/tab.cc:694-782).
        if tab.is_some() || on_button || address.is_focused() {
            event.prevent_default();
        }
        if let Some(id) = tab.filter(|_| button == 1 || !on_button) {
            self.pressed_tab.set(Some((button, id)));
            if button == 0 {
                self.activate(Action::ActivateTab(id));
            }
        }
    }

    fn bind_address(self: &Rc<Self>, address: &Element) -> io::Result<()> {
        for kind in ["focus", "input", "selectionchange"] {
            let input = address.clone();
            self.listen(address, kind, move |script, _| {
                if input.is_focused() {
                    if let (Some(text), Some(range)) = (input.value(), input.selection_range()) {
                        script.edit(Edit::Changed(text, range));
                    }
                }
            })?;
        }
        self.listen(address, "blur", |script, _| script.edit(Edit::Blur))?;
        for kind in ["beforeinput", "compositionstart"] {
            let input = address.clone();
            self.listen(address, kind, move |script, _| {
                script.omnibox.finish_press(&input, None)
            })?;
        }
        let input = address.clone();
        self.listen(address, "keydown", move |script, event| {
            script.omnibox.finish_press(&input, None);
            let Some(key) = event.keyboard_event() else {
                return;
            };
            if key.isComposing() || key.keyCode() == 229 || script.panel.borrow().menu().is_some() {
                return;
            }
            let submit = match key.key() {
                "Enter" => true,
                "Escape" => false,
                _ => return,
            };
            drop(key);
            event.prevent_default();
            if !submit {
                script.edit(Edit::Revert);
            } else if let Some(text) = input.value().filter(|text| !text.trim().is_empty()) {
                (&script.contents)
                    .navigate(DOMString::Text(omnibox::destination_for_input(text)))
                    .expect("infallible navigation");
            }
        })
    }

    fn click(&self, event: &Event, address: &Element) -> IDLResult<()> {
        let pressed = self.pressed_tab.take();
        let mut contents = &self.contents;
        let Some(button) = event
            .closest_html_element("button")
            .and_then(|button| button.id())
        else {
            // A tap may have no mouse press. Leave clicks inside the editor to
            // the editor, including the caret placed by a second click.
            if let Some(id) = tab_id(event) {
                if pressed != Some((0, id)) {
                    self.activate(Action::ActivateTab(id));
                }
            } else if !address.is_focused()
                && event.closest_html_element("input").is_none()
                && event
                    .closest_html_element("div")
                    .and_then(|node| node.id())
                    .as_deref()
                    == Some("omnibox")
            {
                self.edit(Edit::Focus);
            }
            return Ok(());
        };
        match button.strip_prefix("panel-").unwrap_or(&button) {
            "back" => contents.goBack()?,
            "forward" => contents.goForward()?,
            "reload" if contents.isLoading()? => contents.stop()?,
            "reload" => contents.reload()?,
            "home" => contents.navigate(DOMString::Text("about:home".into()))?,
            "menu" => self.activate(Action::Menu(MenuKind::Browser)),
            "tabsearch" => self.activate(Action::Menu(MenuKind::Tabs)),
            "site" => self.activate(Action::Menu(MenuKind::Site)),
            "cancel" => self.edit(Edit::Cancel),
            "clear" => self.edit(Edit::Clear),
            "shade" | "info" => self.activate(Action::Dismiss),
            "newtab" => self.activate(Action::NewTab),
            "close" => self.activate(Action::CloseActiveTab),
            #[cfg(feature = "devtools-panel")]
            "devtools" => self.activate(Action::ToggleDevTools),
            id => {
                let Some((action, id)) = id.split_once('-') else {
                    return Ok(());
                };
                let Ok(id) = id.parse() else { return Ok(()) };
                self.activate(match action {
                    "activate" => Action::ActivateTab(id),
                    "close" => Action::CloseTab(id),
                    _ => return Ok(()),
                });
            }
        }
        event.prevent_default();
        Ok(())
    }
}

fn tab_id(event: &Event) -> Option<u64> {
    event
        .closest_html_element("div")?
        .id()?
        .strip_prefix("tab-")?
        .parse()
        .ok()
}
