//! Named access on the Window object: the named getter of the Window's
//! named properties object (Blink WindowProperties::AnonymousNamedGetter,
//! core/frame/window_properties.cc:22-112 at 6c1d401f), answered over the
//! current Document. The runtime calls it as the named property callback
//! on the realm global (`webapi_bindings::named_properties::
//! WindowPropertiesBinding`), after the global's own properties and
//! Window.prototype missed and before EventTarget.prototype /
//! Object.prototype (which shadow a named item: the generated descriptor
//! callback's GetRealNamedPropertyAttributesInPrototypeChain). Each call
//! reads the live Document (its named-item counts, TreeScope ID map and
//! child frames); nothing is cached here.
use super::*;

impl DOMJavaScriptBindings {
    /// The document-tree child browsing context step of AnonymousNamedGetter
    /// (window_properties.cc:37-61): FrameTree::ScopedChild(name)'s content
    /// window, read through the Page's frame door with the runtime. `None`
    /// for any other call, or when no child frame has that name (the
    /// Document's named items then answer synchronously, in
    /// `WindowNamedProperty`).
    pub(super) fn PrepareWindowNamedChild(&self, call: &HostCall<'_>) -> Option<HostContinuation> {
        if call.receiver != 0
            || call.operation != HostOperation::kCall
            || call.binding.is_some()
            || NamedPropertyCallback::FromMember(call.member) != Some(NamedPropertyCallback::Getter)
        {
            return None;
        }
        let Some(HostValue::String(name)) = call.arguments.first() else {
            return None;
        };
        let owner = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let frame_owner = document.ScopedChildFrameOwner(name)?;
            document.Node(frame_owner).Id()
        };
        let getter = self.services.host.read_frame.clone()?;
        // Step 3's cross-origin name check is the frame door's: it answers
        // the WindowProxy of the child's current Window.
        Some(Box::new(move |runtime| getter(owner, FrameProperty::ContentWindow, runtime)))
    }

    /// The Document step of AnonymousNamedGetter (window_properties.cc:
    /// 70-111): an element with id `name` that is the only one and no
    /// named item answers itself (getElementById); otherwise the
    /// Document's WindowNamedItems collection answers its one element, or
    /// itself when it has several. No match leaves the name unanswered
    /// (OrdinaryGetOwnProperty). The named properties object has no other
    /// callback.
    pub(super) fn WindowNamedProperty(
        &self,
        callback: NamedPropertyCallback,
        arguments: &[HostValue],
    ) -> HostResult {
        let Some(HostValue::String(name)) = arguments.first() else {
            return Self::unhandled();
        };
        if callback != NamedPropertyCallback::Getter {
            return Self::unhandled();
        }
        let root = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let root = document.Root();
            // HTMLDocument::HasNamedItem / TreeScope::HasElementWithId.
            let has_named_item = document.HasNamedItem(name);
            let has_id_item = document.TreeScopeHasElementWithId(root, name);
            if !has_named_item && !has_id_item {
                return Self::unhandled();
            }
            if !has_named_item
                && !document.TreeScopeContainsMultipleElementsWithId(root, name)
            {
                return webapi_dom::node::NodeReference(
                    document,
                    document.FindElementByIdInTreeScope(root, name),
                );
            }
            document.Node(root).Id()
        };
        // Document::WindowNamedItems (document.cc:7927-7929): the
        // Document's cached WindowNameCollection for `name`.
        let items = self.collection(root, "windowNamedItems", name);
        let members = {
            let collections = self.collections.borrow();
            let Some(collection) = collections.get(&items.id) else {
                return Self::unhandled();
            };
            self.collection_nodes(collection).into_owned()
        };
        match members.as_slice() {
            [] => Self::unhandled(),
            [element] => Self::value(HostValue::Object(HostObjectRef { id: *element })),
            _ => Self::value(HostValue::Object(items)),
        }
    }
}
