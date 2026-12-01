//! Handoffs to the HTML area's ValidityState wrappers
//! (`webapi_html::internals_bindings`); a flag read runs as the control's
//! generated HTML operation.
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn IsValidityState(&self, receiver: HostObjectId) -> bool {
        self.InternalsArea().IsValidityState(receiver)
    }

    pub(super) fn ValidityStateFor(&self, control: HostObjectId) -> HostResult {
        self.InternalsArea().ValidityStateFor(control)
    }

    pub(super) fn DispatchValidityState(&self, receiver: HostObjectId, operation: IDLOperation, member: &str, arguments: &[HostValue]) -> Option<HostResult> {
        Some(match self.InternalsArea().ValidityStateOperation(receiver, operation, member, arguments)? {
            Ok((control, operation)) => self.RunGenerated(control, GeneratedOperation::Html(operation)),
            Err(unhandled) => unhandled,
        })
    }
}
