//! Handoffs to the DOM area's DOMTokenList wrappers
//! (`webapi_dom::platform_objects`): Element.classList over `class`,
//! Element.part over `part`,
//! HTMLIFrameElement.sandbox over `sandbox`, relList over `rel`
//! (link, a, area, form), HTMLLinkElement.sizes over `sizes`, blocking over
//! `blocking` (link, script, style) and HTMLOutputElement.htmlFor over `for`.
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn IsTokenList(&self, receiver: HostObjectId) -> bool {
        self.DOMArea().IsTokenList(receiver)
    }

    pub(super) fn TokenListFor(&self, element: HostObjectId, attribute: &'static str) -> HostResult {
        self.DOMArea().TokenListFor(element, attribute)
    }

    pub(super) fn DispatchGeneratedTokenList(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        self.DOMArea().DispatchGeneratedTokenList(receiver, operation, member, arguments)
    }
}
