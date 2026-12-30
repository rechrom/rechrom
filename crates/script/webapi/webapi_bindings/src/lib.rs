//! WebAPI bindings runtime: the JS <-> IDL layer shared by every WebAPI area
//! (Blink third_party/blink/renderer/bindings/core/v8 helpers). It holds the
//! bootstrap WebIDL sources, host-result builders, IDL value conversion and
//! argument readers, DOMException records, native-object reference access,
//! the WHATWG URL record shared by Location, History and URL, and the runtime
//! half of the generated WebIDL bindings (`idl`: IDL value conversion,
//! exceptions and the interface registry). It names only the `javascript`
//! embedding API and value roots,
//! never a document engine (`dom`, `style`, `layout`, `paint`,
//! `interaction`); guard: `tools/crate_ladder`.
#![feature(allocator_api)]
#![allow(non_snake_case)]

pub mod arguments;
pub mod binding_member;
pub mod bootstrap;
pub mod dom_exception;
pub mod host_result;
pub mod idl;
pub mod idl_conversion;
pub mod named_properties;
pub mod native_reference;
pub mod typed_array;
pub mod url_record;
pub mod web_crypto;
pub use webcrypto;
pub mod wrapper_store;

/// Native conventions exposed by Window and worker APIs. These are
/// independent of the User-Agent and the compositor's output buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionContextPreferences {
    pub native_crlf: bool,
    pub gzip_os_code: u8,
    pub prefer_rgba8_canvas: bool,
}

impl Default for ExecutionContextPreferences {
    fn default() -> Self {
        Self {
            native_crlf: false,
            gzip_os_code: 3,
            prefer_rgba8_canvas: false,
        }
    }
}
