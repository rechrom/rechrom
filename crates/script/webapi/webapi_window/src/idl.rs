//! The generated WebIDL bindings of this area's `idl/` directory
//! (`webidl_codegen`, run by build.rs): per interface the `<Name>Impl`
//! trait, `Dispatch<Name>` and `<Name>_INTERFACE`, plus `INTERFACES` and
//! the bootstrap installation `BOOTSTRAP_SOURCE`. `bindings` implements the
//! traits over the Window-owned objects.

include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
