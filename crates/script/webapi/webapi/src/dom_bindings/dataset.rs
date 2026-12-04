//! Handoffs to the DOM area's DOMStringMap wrappers
//! (`webapi_dom::platform_objects`, HTMLOrSVGOrMathMLElement.dataset).
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn PrepareDataset(&self, element: HostObjectId) -> HostContinuation {
        self.DOMArea().PrepareDataset(element, self.prototypes.get("DOMStringMap").cloned())
    }

    pub(super) fn CallDataset(&mut self, holder: HostObjectId, callback: NamedPropertyCallback, arguments: &[HostValue]) -> HostResult {
        self.DOMArea().CallDataset(holder, callback, arguments, &|name, message| self.CreateNativeDOMExceptionValues(name, message))
    }
}
