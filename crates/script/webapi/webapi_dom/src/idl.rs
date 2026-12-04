//! The generated WebIDL bindings of this area's `idl/` directory
//! (`webidl_codegen`, run by build.rs): per interface the `<Name>Impl`
//! trait, `Dispatch<Name>` and `<Name>_INTERFACE`, plus `INTERFACES`.
//! The area's native implementations live beside it (`node_binding`, `range_binding`);
//! `bindings` selects the implementation for a receiver.

include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
