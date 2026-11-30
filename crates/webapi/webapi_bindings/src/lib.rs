//! WebAPI bindings runtime: the JS <-> IDL layer shared by every WebAPI area
//! (Blink third_party/blink/renderer/bindings/core/v8 helpers). It holds the
//! bootstrap WebIDL sources, host-result builders, IDL value conversion and
//! argument readers, DOMException records, native-object reference access
//! and the WHATWG URL record shared by Location, History and URL. It names only the `javascript` embedding API and value roots,
//! never a document engine (`dom`, `style`, `layout`, `paint`,
//! `interaction`); guard: `tools/crate_ladder`.
#![allow(non_snake_case)]

pub mod arguments;
pub mod bootstrap;
pub mod dom_exception;
pub mod host_result;
pub mod idl_conversion;
pub mod native_reference;
pub mod typed_array;
pub mod url_record;
