//! The generated WebIDL bindings of this area's `idl/` directory
//! (`webidl_codegen`, run by build.rs): per interface the `<Name>Impl`
//! trait, `Dispatch<Name>` and `<Name>_INTERFACE`, the `*Init` /
//! `*Options` dictionaries with their readers and writers, plus
//! `INTERFACES`. The area's native implementations live beside it
//! (`script_event_binding`, `event_target_binding`); `bindings` selects the
//! implementation for a receiver.

include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
