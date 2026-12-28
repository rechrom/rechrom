use super::*;
use crate::features::CanvasContexts;
use webapi_bindings::idl::IDLOperation;
use webapi_webgl::{bindings, context_table::WebGLContexts};

pub struct WebGL;
impl WebApiFeature for WebGL {
    fn install(self, registry: &mut WebApiRegistry) {
        registry.bindings(bindings::INTERFACES, bindings::BOOTSTRAP_SOURCE);
        registry.canvas(|| Box::new(Contexts(WebGLContexts::new())));
    }
}
struct Contexts(WebGLContexts);
impl CanvasContexts for Contexts {
    fn get_context(
        &self,
        canvas: u64,
        owner: &dyn Fn() -> Rc<std::cell::RefCell<canvas::HTMLCanvasElementState>>,
        name: &str,
        kind: canvas::CanvasContextType,
        attributes: canvas::CanvasContextCreationAttributesCore,
    ) -> Option<HostResult> {
        matches!(
            kind,
            canvas::CanvasContextType::WebGL1 | canvas::CanvasContextType::WebGL2
        )
        .then(|| self.0.GetContext(canvas, owner, name, kind, attributes))
    }
    fn interface(&self, id: u64) -> Option<&'static str> {
        self.0.WrapperInterfaceName(id)
    }
    fn implements(&self, id: u64, interface: &str) -> Option<bool> {
        self.0.Implements(id, interface)
    }
    fn prepare(&self, id: u64, member: &str, arguments: &[HostValue]) -> Option<HostContinuation> {
        if !self.0.Contains(id) {
            return None;
        }
        bindings::PrepareContextMember(&self.0, id, member, arguments)
    }
    fn call(
        &self,
        id: u64,
        member: &str,
        arguments: &[HostValue],
        dirty: &mut dyn FnMut(u64),
    ) -> Option<HostResult> {
        if !self.0.Contains(id) {
            return None;
        }
        let mut notify = || {
            if let Some(canvas) = self.0.CanvasFor(id) {
                dirty(canvas)
            }
        };
        Some(
            bindings::Dispatch(
                &self.0,
                id,
                IDLOperation::Call,
                member,
                arguments,
                &mut notify,
            )
            .unwrap_or_else(|| {
                bindings::CallHostMember(&self.0, id, member, arguments, &mut notify)
            }),
        )
    }
}
