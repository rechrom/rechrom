//! Handoffs to the DOM area's DOMStringMap wrappers
//! (`webapi_dom::platform_objects`, HTMLOrSVGOrMathMLElement.dataset).
use super::*;
pub(super) use webapi_dom::platform_objects::DATASET_NAMED_MEMBERS;

impl DOMJavaScriptBindings {
    pub(super) fn PrepareDataset(&self, element: HostObjectId) -> HostContinuation {
        self.DOMArea().PrepareDataset(element, self.prototypes.get("DOMStringMap").cloned())
    }

    pub(super) fn CallDataset(&mut self, holder: HostObjectId, member: &str, arguments: &[HostValue]) -> HostResult {
        self.DOMArea().CallDataset(holder, member, arguments, &|name, message| self.CreateNativeDOMExceptionValues(name, message))
    }
}
