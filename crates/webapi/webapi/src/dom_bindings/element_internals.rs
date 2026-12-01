//! Routing of ElementInternals' `__internals*` members to the HTML area
//! (`webapi_html::element_internals`), with the labels collection and the
//! form value conversion of the Window's store.
use super::*;
impl DOMJavaScriptBindings {
    pub(super) fn CallElementInternals(
        &mut self,
        receiver: u64,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        let store = &self.native_store;
        let services = webapi_html::element_internals::ElementInternalsServices {
            labels: &|| HostValue::Object(self.collection(receiver, "labels", "")),
            form_value: &|value| store.ElementInternalsValue(value),
            throw: &webapi_dom::dom_exception::ThrowDOMException,
        };
        webapi_html::element_internals::CallElementInternals(
            &self.document,
            &services,
            receiver,
            member,
            arguments,
        )
    }
}
