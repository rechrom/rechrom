//! The generated WebIDL bindings of this area's `idl/` directory
//! (`webidl_codegen`, run by build.rs): per interface the `<Name>Impl`
//! trait, `Dispatch<Name>` and `<Name>_INTERFACE`, the CSSStyleSheetInit
//! dictionary, the FontFaceSetLoadStatus enum and `INTERFACES`. The
//! native implementations live beside it (`css_style_declaration`,
//! `computed_style`, `style_sheet`, `font_face_set`); `bindings` selects
//! the implementation for a receiver.

include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
