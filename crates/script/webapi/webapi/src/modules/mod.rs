//! Optional Blink modules. Only the embedding chooses a preset or individual
//! factories. No registration via statics, constructors or a global inventory.
use crate::features::{LocalObject, WindowSupplement, WindowWrapperStore};
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostOperation, HostResult, HostValue,
};
use std::rc::Rc;
use webapi_bindings::wrapper_store::{NativeObjectStore, WrapperStore};

mod audio;
mod database;
mod gpu;
mod webgl;
mod worker;

pub use crate::{WebApiFeature, WebApiFeatures, WebApiRegistry};
pub use audio::WebAudio;
pub use database::IndexedDB;
pub use gpu::WebGPU;
pub use webgl::WebGL;
pub use worker::Worker;

/// The CSS Font Loading API supplements Document independently of
/// stylesheet @font-face rules and the system font provider.
pub struct FontLoading;

impl FontLoading {
    pub const AVAILABLE: bool = dom::font_loading::FONT_LOADING_API;
}

impl WebApiFeature for FontLoading {
    fn install(self, registry: &mut WebApiRegistry) {
        use webapi_css::idl::{FONT_LOADING_BOOTSTRAP_SOURCE, FONT_LOADING_INTERFACES};
        assert!(Self::AVAILABLE, "FontLoading is disabled in this build");
        registry.bindings(FONT_LOADING_INTERFACES, FONT_LOADING_BOOTSTRAP_SOURCE);
        registry.readonly("Document", "fonts");
    }
}

fn attribute(call: &HostCall<'_>, interface: &str, member: &str) -> bool {
    call.receiver == 0
        && call.operation == HostOperation::kCall
        && call.member == "__domAttributeGetter"
        && matches!(call.arguments,[_,HostValue::String(i),HostValue::String(m),..] if i==interface && m==member)
}
