//! WindowProperties (Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/frame/window_properties.cc/.h, window_properties.idl): the realm's
//! named properties object (Web IDL 3.7.4), which the generated bindings put
//! between Window.prototype and EventTarget.prototype, so the global's own
//! and inherited properties win over named access. Its named getter,
//! WindowProperties::AnonymousNamedGetter, answers the Window's child
//! browsing contexts by name first (FrameTree::ScopedChild, through the
//! Page's frame door), then the Document's window named items
//! (HTMLDocument::HasNamedItem / TreeScope::HasElementWithId, then
//! Document::WindowNamedItems): the one element, or the live
//! WindowNameCollection when several match. Window is
//! [LegacyUnenumerableNamedProperties] and WindowProperties declares no
//! named setter or deleter, so the object has neither, and no enumerator.
//!
//! The object is created once by the DOM bootstrap
//! (`idl_runtime.js` idlCompleteBootstrap calls the realm host function
//! `CREATE_WINDOW_NAMED_PROPERTIES`). Its holder is the global object
//! (receiver 0): the callbacks reach the realm global host, which hands them
//! to the Window's current Document's bindings, so a Window reused by a new
//! Document (LocalDOMWindow::ClearForReuse) answers from that Document.
use super::*;
use javascript::javascript_runtime::{HostNamedPropertiesBinding, HostNamedSetterConversion};

/// The realm host function that creates the named properties object.
pub(super) const CREATE_WINDOW_NAMED_PROPERTIES: &str = "__windowNamedProperties";

/// The window named items a name selects (window_properties.cc
/// AnonymousNamedGetter: `items->HasExactlyOneItem()` returns the element,
/// otherwise the collection).
enum WindowNamedItems {
    None,
    One(HostObjectId),
    Several(HostObjectRef),
}

impl DOMJavaScriptBindings {
    /// Whether `call` is one of the WindowProperties host calls on the
    /// global: the creation of the named properties object, or its named
    /// getter / query callback (`webapi_bindings::named_properties`).
    pub(super) fn PrepareWindowProperties(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.symbol != HostSymbol::kNone
            || call.binding.is_some()
        {
            return None;
        }
        if call.member == CREATE_WINDOW_NAMED_PROPERTIES {
            return Some(self.PrepareWindowNamedPropertiesObject());
        }
        match NamedPropertyCallback::FromMember(call.member)? {
            callback @ (NamedPropertyCallback::Getter | NamedPropertyCallback::Query) => {
                Some(self.PrepareWindowNamedProperty(callback, call.arguments))
            }
            _ => None,
        }
    }

    /// The named properties object (V8WindowProperties' interceptor
    /// template, Web IDL 3.7.4): a platform object whose [[Prototype]] is
    /// EventTarget.prototype and whose named getter and query call back on
    /// the global (receiver 0). It keeps no wrapper identity of its own.
    fn PrepareWindowNamedPropertiesObject(&self) -> HostContinuation {
        let prototype = self
            .prototypes
            .get("EventTarget")
            .cloned()
            .map_or(HostValue::Null(JavaScriptNull), HostValue::JavaScriptValue);
        Box::new(move |runtime| {
            runtime.CreateNamedPropertiesObject(&HostNamedPropertiesBinding {
                holder: HostValue::Object(HostObjectRef { id: 0 }),
                wrapper: false,
                prototype,
                getter: NamedPropertyCallback::Getter.Member().into(),
                setter: String::new(),
                query: NamedPropertyCallback::Query.Member().into(),
                setter_conversion: HostNamedSetterConversion::Any,
                deleter: String::new(),
                enumerator: String::new(),
            })
        })
    }

    /// WindowProperties::AnonymousNamedGetter (window_properties.cc) for
    /// the getter, and the query that asks whether it answers.
    fn PrepareWindowNamedProperty(
        &self,
        callback: NamedPropertyCallback,
        arguments: &[HostValue],
    ) -> HostContinuation {
        let Some(HostValue::String(name)) = arguments.first() else {
            return Box::new(|_| Self::unhandled());
        };
        let name = name.clone();
        // Search named items in the document: HasNamedItem /
        // HasElementWithId first, so an unregistered name (every
        // undeclared global read) walks nothing.
        let items = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let nodes = document.WindowNamedItems(&name);
            match nodes.as_slice() {
                [] => WindowNamedItems::None,
                [node] => WindowNamedItems::One(document.Node(*node).Id()),
                _ if callback == NamedPropertyCallback::Query => {
                    WindowNamedItems::One(document.Node(nodes[0]).Id())
                }
                _ => {
                    let root = document.Node(document.Root()).Id();
                    drop(owner);
                    // Document::WindowNamedItems: the document's cached
                    // WindowNameCollection for this name.
                    WindowNamedItems::Several(self.collection(root, "windowNamedItems", &name))
                }
            }
        };
        let child_frame = self.services.host.read_named_child_frame.clone();
        Box::new(move |runtime| {
            // The document-tree child browsing context name property set:
            // FrameTree::ScopedChild(name), before any element.
            if let Some(read) = child_frame.as_ref() {
                if let Some(window) = read(name.as_str(), &mut *runtime) {
                    return match callback {
                        NamedPropertyCallback::Query => Self::value(HostValue::Boolean(true)),
                        _ => window,
                    };
                }
            }
            let value = match items {
                WindowNamedItems::None => return Self::unhandled(),
                WindowNamedItems::One(id) => HostValue::Object(HostObjectRef { id }),
                WindowNamedItems::Several(collection) => HostValue::Object(collection),
            };
            match callback {
                NamedPropertyCallback::Query => Self::value(HostValue::Boolean(true)),
                _ => Self::value(value),
            }
        })
    }
}
