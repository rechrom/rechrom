//! The interface whose per-context prototype a wrapper takes (Blink: the
//! WrapperTypeInfo of the wrapped C++ object selects it,
//! v8_per_context_data.cc:96-140). The facade only picks the table that
//! owns the receiver; the interface names are the owning areas'
//! (`webapi_dom::bindings::WrapperInterfaceName` over the HTML area's
//! html_tag_names.json5 table, the CSS and WebGL wrapper tables, the
//! events area's bound Events).
use super::*;
use std::borrow::Cow;

impl DOMJavaScriptBindings {
    /// The interface of wrapper `id`, or None when no table of this realm
    /// owns it.
    pub(super) fn WrapperInterface(&self, id: HostObjectId) -> Option<Cow<'static, str>> {
        if let Some(name) = self.css_wrappers.borrow().InterfaceName(id) {
            return Some(Cow::Borrowed(name));
        }
        if let Some(name) = self.services.EventInterfaceName(id) {
            // Interaction has no native CustomEvent: the wrapper with a
            // detail_ is one (custom_event.h InterfaceName).
            if self.services.events.borrow().CustomEventDetail(id).is_some() {
                return Some(Cow::Borrowed("CustomEvent"));
            }
            return Some(Cow::Owned(name));
        }
        // A media element's TextTrackList (`text_tracks`).
        if self.IsTextTrackList(id) {
            return Some(Cow::Borrowed("TextTrackList"));
        }
        if let Some(name) = self.native_record_classes.borrow().get(&id) {
            return Some(Cow::Borrowed(*name));
        }
        if let Some(name) = self.canvas_contexts.iter().find_map(|c| c.interface(id)) {
            return Some(Cow::Borrowed(name));
        }
        if let Some(collection) = self.collections.borrow().get(&id) {
            return Some(Cow::Borrowed(CollectionInterfaceName(&collection.kind)));
        }
        // cpp: webapi/dom_bindings.cc:1043-1094
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(id)?;
        Some(Cow::Borrowed(webapi_dom::bindings::WrapperInterfaceName(
            document,
            index,
            &webapi_html::bindings::InterfaceName,
            self.svg_properties.is_some(),
        )))
    }
}
