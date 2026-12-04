//! The generated WebIDL bindings of this area's `idl/` directory
//! (`webidl_codegen`, run by build.rs): per interface the `<Name>Impl`
//! trait, `Dispatch<Name>` and `<Name>_INTERFACE`, plus `INTERFACES`.
//! The native implementations live beside it (`input_element`,
//! `option_element`, `select_element`, `dialog_element`, `details_element`,
//! `image_element`); `bindings` selects the implementation for a receiver.

include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
