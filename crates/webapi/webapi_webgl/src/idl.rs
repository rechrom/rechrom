//! The generated WebIDL bindings of this area's `idl/` directory
//! (`webidl_codegen`, run by build.rs): the `WebGLRenderingContextImpl` and
//! `WebGL2RenderingContextImpl` traits with their `Dispatch*` functions, the
//! interface-object-only WebGL object interfaces, the registration entries,
//! the WebGLContextAttributes dictionary, `INTERFACES` and
//! `BOOTSTRAP_SOURCE`. The native implementation is
//! `bindings::WebGLContextBinding`.

include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
