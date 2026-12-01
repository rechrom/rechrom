//! ValidityState wrappers (`webapi_html::validity_state`) in the Window's
//! native wrapper store: a control's [SameObject] `validity` and the
//! routing of the generated ValidityState members to the control's
//! constraint validation.
use super::*;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use webapi_html::validity_state::NativeValidityState;

impl DOMJavaScriptBindings {
    fn ValidityState(&self, id: HostObjectId) -> Option<Rc<NativeValidityState>> {
        self.native_store
            .NativeFromValue(&HostValue::Object(HostObjectRef { id }))
    }

    /// Whether wrapper `receiver` is a ValidityState.
    pub(super) fn IsValidityState(&self, receiver: HostObjectId) -> bool {
        self.ValidityState(receiver).is_some()
    }

    /// ListedElement::validity / ElementInternals::validity of `control`:
    /// its one ValidityState wrapper.
    pub(super) fn ValidityStateFor(&self, control: HostObjectId) -> HostResult {
        if !webapi_html::form_validation::IsValidityControl(&self.document, control) {
            return Self::type_error("Illegal invocation");
        }
        let native: Rc<dyn ScriptNativeObject> = self.validity_states.For(control);
        let id = self.native_store.EnsureObject(native);
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// A member of the generated ValidityState on wrapper `receiver`: the
    /// flag read on its control. `None` when `receiver` is not a
    /// ValidityState.
    pub(super) fn DispatchValidityState(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let state = self.ValidityState(receiver)?;
        let Some(operation) = webapi_html::validity_state::DispatchValidityState(
            &state, operation, member, arguments,
        ) else {
            return Some(Self::unhandled());
        };
        Some(self.RunGenerated(state.control, GeneratedOperation::Html(operation)))
    }
}
