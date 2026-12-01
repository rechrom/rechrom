//! Handoffs to the DOM area's live Range wrappers
//! (`webapi_dom::platform_objects`, core/dom/range.cc); DOMSelection is
//! dispatched there with the Page's FrameSelection door.
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn CloneRange(&self, receiver: HostObjectId) -> Option<HostResult> {
        self.DOMArea().CloneRange(receiver)
    }

    pub(super) fn IsNativeRange(&self, id: HostObjectId) -> bool {
        self.DOMArea().NativeRange(id).is_some()
    }

    pub(super) fn DispatchGeneratedRange(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        self.DOMArea().DispatchGeneratedRange(receiver, operation, member, arguments)
    }

    pub(super) fn CreateRange(&self, document_id: HostObjectId) -> HostResult {
        self.DOMArea().CreateRange(document_id)
    }

    pub(super) fn PrepareRangeSelection(
        &self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        self.DOMArea().PrepareRangeSelection(receiver, member, arguments)
    }
}
