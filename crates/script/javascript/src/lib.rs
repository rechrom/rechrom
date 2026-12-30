#![allow(non_snake_case, non_camel_case_types)]
#![feature(allocator_api)]

pub mod serialized_script_value;
pub use serialized_script_value::{JavaScriptSerializationError, SerializedScriptValue};
pub mod code_cache;
pub mod javascript_runtime;
pub mod native_agent_microtasks;
pub mod script_engine;

pub mod quickjs_javascript_runtime;
pub use javascript_runtime::{HostTimeZone, JavaScriptRuntime, RuntimeOptions, ScriptRuntimeProvider};
pub use quickjs::quickjs::InitializeCallFrameArena as InitializeQuickJsCallFrames;
pub use quickjs_javascript_runtime::{QuickJsProvider, Wasm};
pub use wasm_engine;

pub mod script_regexp;
