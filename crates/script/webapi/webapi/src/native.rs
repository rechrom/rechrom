//! Rust bindings for precompiled, embedder-supplied scripts. An inert HTML
//! data block identifies an entry point. No source, module or capability
//! is resolved from markup. All handles are scoped to one Document.
use crate::dom_bindings::DOMJavaScriptBindings;
use dom::DOM;
use interaction::events::{EventRef, KeyboardEvent, MouseEvent};
use interaction::queries::TextControlSelectionSnapshot;
use std::cell::{Ref, RefCell};
use std::collections::HashSet;
use std::io;
use std::rc::{Rc, Weak};
use webapi_events::event_listeners::{NativeEventListener, NativeEventListeners};

enum Targets {
    Window(Weak<RefCell<DOMJavaScriptBindings>>),
    Native(NativeEventListeners),
}

/// A precompiled, document-local entry supplied by the embedding.
pub type Installer = Box<dyn FnOnce(&Window) -> io::Result<()>>;

pub struct Scripts {
    owner: Weak<RefCell<DOM>>,
    frame: interaction::Interaction<'static>,
    targets: Targets,
    started: RefCell<HashSet<dom::Element>>,
    pending: RefCell<Vec<(String, Installer)>>,
}

impl Scripts {
    pub fn new(
        owner: &Rc<RefCell<DOM>>,
        bindings: Option<&Rc<RefCell<DOMJavaScriptBindings>>>,
        registry: Rc<interaction::events::EventHandlerRegistryTargets>,
        frame: interaction::Interaction<'static>,
    ) -> Rc<Self> {
        let targets = match bindings {
            Some(bindings) => Targets::Window(Rc::downgrade(bindings)),
            None => Targets::Native(NativeEventListeners::Bind(owner, registry, &frame)),
        };
        Rc::new(Self {
            owner: Rc::downgrade(owner),
            frame,
            targets,
            started: RefCell::default(),
            pending: RefCell::default(),
        })
    }

    /// A registration is consumed by the first matching element in this
    /// Document. Markup cannot request a function from another Document.
    pub fn register(self: &Rc<Self>, id: &str, install: Installer) -> io::Result<()> {
        if id.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty native script id",
            ));
        }
        if self.pending.borrow().iter().any(|(name, _)| name == id) {
            return Ok(());
        }
        self.pending.borrow_mut().push((id.to_owned(), install));
        self.run_ready()
    }

    /// Check only registered IDs through the live TreeScope index. Never
    /// hold the queue or DOM borrow while an installer runs.
    pub fn run_ready(self: &Rc<Self>) -> io::Result<()> {
        if self.pending.borrow().is_empty() {
            return Ok(());
        }
        let document = Document(Rc::downgrade(self));
        let mut index = 0;
        while index < self.pending.borrow().len() {
            let Some(entry) = document.get_element_by_id(&self.pending.borrow()[index].0) else {
                index += 1;
                continue;
            };
            let (_, install) = self.pending.borrow_mut().remove(index);
            if !entry.is_script() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid native script element",
                ));
            }
            // HTMLScriptElement's already started flag belongs to the element.
            if self.started.borrow_mut().insert(entry.handle) {
                install(&Window {
                    document: document.clone(),
                })?;
            }
        }
        Ok(())
    }
}

pub struct Window {
    document: Document,
}

impl Window {
    pub fn document(&self) -> &Document {
        &self.document
    }
}

#[derive(Clone)]
pub struct Document(Weak<Scripts>);

impl Document {
    fn read<T>(
        &self,
        f: impl FnOnce(&dom::persistent_document::PersistentDocument) -> Option<T>,
    ) -> Option<T> {
        let owner = self.0.upgrade()?.owner.upgrade()?;
        let dom = owner.borrow();
        let document = dom.GetDocument();
        if document.IsContextDestroyed() {
            return None;
        }
        f(document)
    }

    pub fn get_element_by_id(&self, id: &str) -> Option<Element> {
        self.read(|doc| {
            let index = doc.FindElementByIdInTreeScope(doc.Root(), id)?;
            Some(Element {
                document: self.clone(),
                handle: doc.ElementHandle(index)?,
            })
        })
    }
}

#[derive(Clone)]
pub struct Element {
    document: Document,
    handle: dom::Element,
}

impl Element {
    fn is_script(&self) -> bool {
        self.document
            .read(|doc| {
                let node = doc.Node(self.handle.Index(doc)?);
                Some(
                    node.IsHTMLElement("script")
                        && node.FindAttribute("type")?.value == "application/x-rechrom-rust"
                        && node.FindAttribute("src").is_none(),
                )
            })
            .unwrap_or(false)
    }

    pub fn id(&self) -> Option<String> {
        self.document.read(|doc| {
            Some(
                doc.Node(self.handle.Index(doc)?)
                    .FindAttribute("id")?
                    .value
                    .clone(),
            )
        })
    }

    pub fn value(&self) -> Option<String> {
        self.document
            .read(|doc| Some(doc.ControlValue(self.handle.Index(doc)?)))
    }

    // Focus and text selection must use the same frame as JS and the
    // editor. Release the DOM borrow before a call can dispatch events.
    fn with_frame<T>(
        &self,
        call: impl FnOnce(&interaction::Interaction<'_>, &Rc<RefCell<DOM>>, u64) -> T,
    ) -> Option<T> {
        let scripts = self.document.0.upgrade()?;
        let owner = scripts.owner.upgrade()?;
        self.document.read(|doc| self.handle.Index(doc))?;
        Some(call(&scripts.frame, &owner, self.handle.Id()))
    }

    pub fn is_focused(&self) -> bool {
        self.with_frame(|frame, _, id| frame.Query().DocumentActiveElementNode() == Some(id))
            .unwrap_or(false)
    }

    pub fn focus(&self) {
        self.with_frame(|frame, owner, id| frame.FocusElementFromScript(owner, id, true));
    }

    /// selectionStart, selectionEnd and selectionDirection in one read.
    pub fn selection_range(&self) -> Option<TextControlSelectionSnapshot> {
        self.with_frame(|frame, owner, id| frame.Query().TextControlSelectionSnapshot(owner, id))?
    }

    pub fn set_selection_range(&self, range: TextControlSelectionSnapshot) {
        self.with_frame(|frame, owner, id| {
            frame.SetTextControlSelectionRange(owner, id, range.start, range.end, range.backward)
        });
    }

    pub fn add_event_listener(
        &self,
        kind: &str,
        callback: impl Fn(&Event<'_>) + 'static,
    ) -> io::Result<()> {
        let scripts = self.document.0.upgrade().ok_or_else(detached)?;
        let owner = scripts.owner.upgrade().ok_or_else(detached)?;
        let id = self.handle.Id();
        let target = match &scripts.targets {
            Targets::Window(bindings) => bindings
                .upgrade()
                .ok_or_else(detached)?
                .borrow()
                .ListenerTarget(id),
            Targets::Native(targets) => targets.Target(&owner, id),
        };
        // Never keep the Document (or its listener table) alive via a callback.
        let document = self.document.clone();
        let listener = NativeEventListener(move |event: &EventRef| {
            callback(&Event {
                document: &document,
                event,
            });
        });
        target
            .addEventListener(kind, Some(Rc::new(listener)), false)
            .then_some(())
            .ok_or_else(detached)
    }
}

fn detached() -> io::Error {
    io::Error::other("native script Document detached")
}

/// A borrowed view of the same Event being dispatched, including retargeting
/// and cancellation. No domain-specific actions live in the bindings.
pub struct Event<'a> {
    document: &'a Document,
    event: &'a EventRef,
}

impl Event<'_> {
    pub fn is_trusted(&self) -> bool {
        self.event.borrow().BaseEvent().isTrusted()
    }

    pub fn default_prevented(&self) -> bool {
        self.event.borrow().BaseEvent().defaultPrevented()
    }

    pub fn prevent_default(&self) {
        self.event.borrow_mut().preventDefault();
    }

    pub fn keyboard_event(&self) -> Option<Ref<'_, KeyboardEvent>> {
        Ref::filter_map(self.event.borrow(), |event| event.AsKeyboardEvent()).ok()
    }

    pub fn mouse_event(&self) -> Option<Ref<'_, MouseEvent>> {
        Ref::filter_map(self.event.borrow(), |event| event.AsMouseEvent()).ok()
    }

    pub fn closest_html_element(&self, tag: &str) -> Option<Element> {
        let node = self.event.borrow().BaseEvent().target()?.ToNode()?;
        self.document.read(|doc| {
            let mut index = node.Index(doc)?;
            loop {
                if doc.Node(index).IsHTMLElement(tag) {
                    return Some(Element {
                        document: self.document.clone(),
                        handle: doc.ElementHandle(index)?,
                    });
                }
                index = doc.ParentOrShadowHostElement(index)?;
            }
        })
    }
}
