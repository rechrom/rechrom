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

fn attribute(call: &HostCall<'_>, interface: &str, member: &str) -> bool {
    call.receiver == 0
        && call.operation == HostOperation::kCall
        && call.member == "__domAttributeGetter"
        && matches!(call.arguments,[_,HostValue::String(i),HostValue::String(m),..] if i==interface && m==member)
}
