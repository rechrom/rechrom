//! The Document's event handler content attributes over this realm's
//! listener targets: HTMLElement::ParseAttribute (html_element.cc:945-961),
//! HTMLBodyElement::ParseAttribute (html_body_element.cc:116-223) and
//! SVGElement::ParseAttribute (svg_element.cc:508-515) call
//! SetAttributeEventListener(event, JSEventHandlerForContentAttribute::
//! Create(GetExecutionContext(), name, value)) for every `on*` attribute
//! change, a null value removing the listener (EventTarget::
//! SetAttributeEventListener, event_target.cc:816-839).
//!
//! The DOM records those changes in attribute order
//! (`dom::attribute_lifecycle::EventHandlerAttributeChange`); the element's
//! EventTarget lives in this realm's listener table, so `Apply` installs the
//! recorded changes before the table is next read: before a listener query
//! of the frame's event dispatch (`DOMEventListenerInterest`), before the
//! realm fires a target's listeners and before every EventTarget binding
//! (add/removeEventListener and the IDL `onfoo` attributes, which read and
//! replace the same attribute listener). The handler stays uncompiled until
//! it is invoked or read (`webapi_events::event_handler_attributes`).
use super::*;
use std::any::Any;
use std::rc::Weak;

use dom::attribute_lifecycle::AttributeLifecycleQueue;
use interaction::events::{EventListenerRef, EventTarget};
use javascript::javascript_runtime::JavaScriptCallbackContext;
use webapi_events::event_handler_attributes::{
    BodyAttributeTarget, BodyEventNameForAttributeName, ContentAttributeHandler,
    ContentAttributeRealm, ContentAttributeScope, EventNameForAttributeName, HandlerType,
};
use webapi_events::event_listeners::{CreateListenerTarget, ListenerBindingGraph, NativeEventContext};

/// HTMLElement::formOwner()'s overriders: ListedElement (button, fieldset,
/// input, object, output, select, textarea) and HTMLImageElement.
const FORM_OWNER_ELEMENTS: &[&str] =
    &["button", "fieldset", "input", "object", "output", "select", "textarea", "img"];

pub(crate) struct EventHandlerAttributes {
    this: Weak<Self>,
    document: Weak<RefCell<DOM>>,
    queue: Rc<AttributeLifecycleQueue>,
    listeners: ListenerTargets,
    event_handler_document: dom::Node,
    host_graph: Weak<DOMHostGraph>,
    registry: Rc<EventHandlerRegistryTargets>,
    window_context: NativeEventContext,
    callback_context: Rc<RefCell<Option<JavaScriptCallbackContext>>>,
    /// The realm's main-world ScriptState, noted from the runtime the
    /// bindings are invoked in: the world a content attribute handler
    /// belongs to (JSEventHandlerForContentAttribute is a main-world
    /// JSBasedEventListener).
    main_world: RefCell<Option<JavaScriptCallbackContext>>,
    native_store: Weak<dyn Any>,
    compiler: RefCell<Option<JavaScriptFunction>>,
    /// DOMJavaScriptBindings::NewListenerSlot's counter: a reference slot is
    /// a host object id of the listener range the host graph clears.
    next_slot: Rc<Cell<u64>>,
    applying: Cell<bool>,
}

impl EventHandlerAttributes {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        document: &Rc<RefCell<DOM>>,
        listeners: ListenerTargets,
        event_handler_document: dom::Node,
        host_graph: &Rc<DOMHostGraph>,
        registry: Rc<EventHandlerRegistryTargets>,
        window_context: NativeEventContext,
        callback_context: Rc<RefCell<Option<JavaScriptCallbackContext>>>,
        native_store: Weak<dyn Any>,
        next_slot: Rc<Cell<u64>>,
    ) -> Rc<Self> {
        let queue = document.borrow().GetDocument().AttributeLifecycle().clone();
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            document: Rc::downgrade(document),
            queue,
            listeners,
            event_handler_document,
            host_graph: Rc::downgrade(host_graph),
            registry,
            window_context,
            callback_context,
            main_world: RefCell::new(None),
            native_store,
            compiler: RefCell::new(None),
            next_slot,
            applying: Cell::new(false),
        })
    }

    /// The bootstrap's `__compileEventHandler`.
    pub(super) fn BindCompiler(&self, compiler: &JavaScriptFunction) {
        *self.compiler.borrow_mut() = Some(compiler.clone());
    }

    /// Notes the realm's main-world context from a runtime the bindings
    /// run in.
    pub(super) fn NoteRuntime(&self, runtime: &dyn JavaScriptHostRuntime) {
        let context = runtime.CallbackContext();
        if context.WorldId() == 0 && context.ContextIsValid() {
            *self.main_world.borrow_mut() = Some(context);
        }
    }

    /// The reused Window's realm (DOMJavaScriptBindings::
    /// CopyWindowIDLBindingsForReuse) keeps its main world.
    pub(super) fn InheritMainWorld(&self, previous: &Self) {
        if self.main_world.borrow().is_none() {
            *self.main_world.borrow_mut() = previous.main_world.borrow().clone();
        }
    }

    /// A query closure for the frame's listener interest.
    pub(super) fn ApplyCallback(&self) -> Rc<dyn Fn()> {
        let this = self.this.clone();
        Rc::new(move || {
            if let Some(this) = this.upgrade() {
                this.Apply();
            }
        })
    }

    /// Runs `body` with the main world as the current ScriptState when no
    /// script is running, as the parser's ParseAttribute and a lazy
    /// compile run in the event target's main-world context
    /// (EventTarget::GetAttributeRegisteredEventListener selects the
    /// handler of the current world, event_target.cc:801-814).
    pub(super) fn InMainWorld<R>(&self, body: impl FnOnce() -> R) -> R {
        struct Restore<'a> {
            slot: &'a RefCell<Option<JavaScriptCallbackContext>>,
            previous: Option<Option<JavaScriptCallbackContext>>,
        }
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                if let Some(previous) = self.previous.take() {
                    *self.slot.borrow_mut() = previous;
                }
            }
        }
        let main = self.main_world.borrow().clone();
        let mut restore = Restore {
            slot: &self.callback_context,
            previous: None,
        };
        if self.callback_context.borrow().is_none() {
            if let Some(main) = main {
                restore.previous = Some(self.callback_context.borrow_mut().replace(main));
            }
        }
        body()
    }

    /// The realm's EventTarget of `id` (DOMJavaScriptBindings::
    /// ListenerTarget's table).
    fn Target(&self, id: HostObjectId) -> Option<Rc<EventTarget>> {
        let document = self.document.upgrade()?;
        let mut listeners = self.listeners.try_borrow_mut().ok()?;
        Some(
            listeners
                .entry(id)
                .or_insert_with(|| {
                    CreateListenerTarget(
                        id,
                        &document,
                        self.event_handler_document,
                        (id == 0).then(|| self.window_context.clone()),
                        self.host_graph.clone() as Weak<dyn ListenerBindingGraph>,
                        &self.registry,
                    )
                })
                .clone(),
        )
    }

    /// Installs the recorded `on*` attribute changes in order.
    pub(crate) fn Apply(&self) {
        if self.applying.get() || !self.queue.HasEventHandlerAttributeChanges() {
            return;
        }
        // JSEventHandlerForContentAttribute::Create returns null without a
        // context that can execute script (cc:25-26): wait for the realm.
        let Some(context) = self.main_world.borrow().clone() else {
            return;
        };
        let Some(document) = self.document.upgrade() else {
            return;
        };
        // Resolve each change's listener target and event under one DOM read.
        let resolved = {
            let Ok(owner) = document.try_borrow() else {
                return;
            };
            let tree = owner.GetDocument();
            let document_id = tree.Node(tree.Root()).Id();
            let mut resolved = Vec::new();
            for change in self.queue.TakeEventHandlerAttributeChanges() {
                let Some(index) = tree.FindNodeById(change.node) else {
                    continue;
                };
                let node = tree.Node(index);
                // An element of a document without a browsing context (a
                // template's contents, a script-created document) still gets
                // its listener (the Window is its execution context); its
                // compile returns null until it is in the Window's Document
                // (Scope, AllowInlineEventHandler).
                if node.Type() != DOMNodeType::kElement {
                    continue;
                }
                let namespace = node.Namespace();
                let body = namespace == DOMNamespace::kHTML
                    && (node.IsHTMLElement("body") || node.IsHTMLElement("frameset"));
                let forwarded = body
                    .then(|| BodyEventNameForAttributeName(&change.name))
                    .flatten();
                let (target, event, handler_type) = match forwarded {
                    Some(BodyAttributeTarget::Window(event, handler_type)) => {
                        (0, event, handler_type)
                    }
                    Some(BodyAttributeTarget::Document(event)) => {
                        (document_id, event, HandlerType::kEventHandler)
                    }
                    // HTMLElement / SVGElement / MathMLElement::ParseAttribute.
                    None if matches!(
                        namespace,
                        DOMNamespace::kHTML | DOMNamespace::kSVG | DOMNamespace::kMathML
                    ) =>
                    {
                        let Some(event) = EventNameForAttributeName(&change.name) else {
                            continue;
                        };
                        (change.node, event, HandlerType::kEventHandler)
                    }
                    None => continue,
                };
                resolved.push((target, event, handler_type, change.name, change.value));
            }
            resolved
        };
        self.applying.set(true);
        self.InMainWorld(|| {
            for (target_id, event, handler_type, name, value) in resolved {
                let Some(target) = self.Target(target_id) else {
                    continue;
                };
                let listener = value.map(|body| {
                    let slot = self.next_slot.get();
                    assert!(slot < 1 << 62, "listener reference slots exhausted");
                    self.next_slot.set(slot + 1);
                    let handler = Rc::new(ContentAttributeHandler::new(
                        name,
                        body,
                        handler_type,
                        self.this.clone() as Weak<dyn ContentAttributeRealm>,
                    ));
                    Rc::new(Listener::new(
                        target_id,
                        ListenerCallback::ContentAttribute(handler),
                        slot,
                        true,
                        Some(context.clone()),
                        self.callback_context.clone(),
                        self.native_store.clone(),
                    )) as EventListenerRef
                });
                let previous = target.GetAttributeEventListener(event);
                target.SetAttributeEventListener(event, listener);
                // A replaced handler's traced callback edge goes with it
                // (DOMJavaScriptBindings::SetEventHandler).
                if let (Some(previous), Some(graph)) = (previous, self.host_graph.upgrade()) {
                    let previous = Listener::From(previous.as_ref());
                    if previous.callback.IsTraced() {
                        graph.ListenerReference(previous.target, previous.reference_slot, None);
                    }
                }
            }
        });
        self.applying.set(false);
    }

    /// The IDL `onfoo` getter of a content attribute handler that has never
    /// tried to compile: EventTarget::GetAttributeEventListener ->
    /// JSEventHandlerForContentAttribute::GetListenerObject compiles it in
    /// the getter's runtime (cc:55-66).
    pub(super) fn PrepareHandlerGet(
        &self,
        target: HostObjectId,
        event_type: &str,
    ) -> Option<HostContinuation> {
        self.Apply();
        let target = self.listeners.borrow().get(&target).cloned()?;
        let listener = self.InMainWorld(|| target.GetAttributeEventListener(event_type))?;
        if !Listener::From(listener.as_ref())
            .callback
            .ContentAttributeHandler()
            .is_some_and(|handler| handler.NeedsCompile())
        {
            return None;
        }
        Some(Box::new(move |runtime: &mut dyn JavaScriptHostRuntime| {
            let listener = Listener::From(listener.as_ref());
            listener.EnsureCompiled(runtime, &mut |runtime: &mut dyn JavaScriptHostRuntime,
                                                   error: &HostValue| {
                runtime.ReportException(error);
            });
            webapi_bindings::host_result::value(listener.callback.Resolve().map_or(
                HostValue::Null(JavaScriptNull),
                HostValue::JavaScriptFunction,
            ))
        }))
    }
}

impl ContentAttributeRealm for EventHandlerAttributes {
    fn Compiler(&self) -> Option<JavaScriptFunction> {
        self.compiler.borrow().clone()
    }
    // JSEventHandlerForContentAttribute::GetCompiledHandler steps 1 and 5
    // (cc:98-154).
    fn Scope(&self, target: HostObjectId) -> Option<ContentAttributeScope> {
        if target == 0 {
            return Some(ContentAttributeScope {
                window: true,
                ..Default::default()
            });
        }
        let document = self.document.upgrade()?;
        let owner = document.try_borrow().ok()?;
        let tree = owner.GetDocument();
        let index = tree.FindNodeById(target)?;
        let node = tree.Node(index);
        // A Document target has no element and no scopes (cc:102-108).
        if node.Type() != DOMNodeType::kElement {
            return Some(ContentAttributeScope::default());
        }
        // cc:134-137 Document::AllowInlineEventHandler: scripting is
        // disabled for a document without a browsing context.
        let window_document = tree.Node(tree.Root()).Id();
        let node_document = node.OwnerDocumentNode().map(|owner| owner.Id());
        if node_document != Some(window_document) {
            return None;
        }
        let html = node.Namespace() == DOMNamespace::kHTML;
        let form_owner = (html && FORM_OWNER_ELEMENTS.iter().any(|name| node.IsHTMLElement(name)))
            .then(|| tree.FormOwner(index))
            .flatten()
            .map(|form| tree.Node(form).Id());
        Some(ContentAttributeScope {
            document: node_document,
            form_owner,
            element: Some(target),
            svg: node.Namespace() == DOMNamespace::kSVG,
            // cc:150-153: body and frameset handlers are the Window's.
            window: html && (node.IsHTMLElement("body") || node.IsHTMLElement("frameset")),
        })
    }
    fn RetainCompiledHandler(
        &self,
        target: HostObjectId,
        slot: u64,
        function: &JavaScriptFunction,
    ) -> ListenerCallback {
        // DOMJavaScriptBindings::StoreListenerCallback.
        if let Some(graph) = self.host_graph.upgrade() {
            graph.ListenerReference(target, slot, Some(function.clone()));
            ListenerCallback::Traced(function.Downgrade())
        } else {
            ListenerCallback::Rooted(function.clone())
        }
    }
}
