//! CSSStyleDeclaration's retained ExecutionContext identity. The document
//! owns the lifetime and counters; no Document borrow escapes a synchronous call.
//! Source: css_style_declaration.h:42-136, PropertySetCSSStyleDeclaration.h:40-45.
//! Blink classes: ExecutionContext (execution_context.h:132-579), DOMWrapperWorld
//! (dom_wrapper_world.h:68-235) and Referrer (referrer.h:42-56), kept together as the
//! retained identities a CSSStyleDeclaration carries.
use crate::css_parser_context::SecureContextMode;
use style_values::css_use_counter::CSSUseCounter;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
pub struct ExecutionContext {
    document_identity: u128,
    lifetime: Arc<AtomicBool>,
    secure: Cell<SecureContextMode>,
    counters: Rc<CSSUseCounter>,
}
#[allow(non_snake_case)]
impl ExecutionContext {
    pub fn new(
        document_identity: u128,
        lifetime: Arc<AtomicBool>,
        secure: SecureContextMode,
        counters: Rc<CSSUseCounter>,
    ) -> Rc<Self> {
        Rc::new(Self {
            document_identity,
            lifetime,
            secure: Cell::new(secure),
            counters,
        })
    }
    pub fn DocumentIdentity(&self) -> u128 {
        self.document_identity
    }
    pub fn IsContextDestroyed(&self) -> bool {
        !self.lifetime.load(Ordering::Acquire)
    }
    pub fn GetSecureContextMode(&self) -> SecureContextMode {
        self.secure.get()
    }
    pub fn SynchronizeSecureContextMode(&self, mode: SecureContextMode) {
        self.secure.set(mode);
    }
    pub fn UseCounter(&self) -> &Rc<CSSUseCounter> {
        &self.counters
    }
}
/// This is the actual optional current-world identity, not a fabricated main
/// world. Native editing has no entered script world and supplies None.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DOMWrapperWorld {
    pub identity: u64,
    pub world_id: i32,
}
pub use foundation::referrer_policy::ReferrerPolicy as CSSReferrerPolicy;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Referrer {
    pub referrer: foundation::String,
    pub policy: CSSReferrerPolicy,
}
impl Referrer {
    pub fn Empty() -> Self {
        Self {
            referrer: foundation::String::from(""),
            policy: CSSReferrerPolicy::StrictOriginWhenCrossOrigin,
        }
    }
}
