//! WebIDL code generator for the WebAPI area crates (the Rechrom
//! counterpart of Blink bindings/scripts/bind_gen, which generates
//! v8_<interface>.cc from the same .idl files).
//!
//! An area crate copies Chromium's pinned `.idl` files into its `idl/`
//! directory and calls [`GenerateForCrate`] from its build.rs. The generator
//! parses them with `weedle2`, merges partials and mixins, validates every
//! extended attribute (unknown ones fail the build) and writes
//! `$OUT_DIR/webidl.rs`, which the crate includes with
//! `include!(concat!(env!("OUT_DIR"), "/webidl.rs"))`. Per interface it
//! emits:
//!
//! - `trait <Name>Impl`: attribute getters (`data()`), setters
//!   (`setData(value)`), operations and constructors with IDL argument and
//!   return types mapped to Rust (`webapi_bindings::idl`), each returning
//!   `IDLResult<T>`;
//! - `fn Dispatch<Name>(imp, operation, member, arguments) -> Option<HostResult>`:
//!   argument count checks, IDL conversions of the host values, overload
//!   selection by argument count, the call, and the result or exception;
//! - `static <Name>_INTERFACE: IDLInterfaceEntry`: name, inheritance,
//!   includes, exposure and the member table for the facade's registry;
//!
//! plus a struct with reader/writer per dictionary and a Rust enum per
//! enumeration, and `static INTERFACES` listing every entry.
#![allow(non_snake_case)]

pub mod emit;
pub mod extended_attributes;
pub mod model;

pub use emit::Options;
pub use model::Source;

/// Generate the Rust bindings for `sources`.
pub fn Generate(sources: &[Source<'_>], options: &Options) -> String {
    let model = model::Lower(sources);
    emit::Emit(&model, options)
}

/// build.rs entry point: generate `$OUT_DIR/webidl.rs` from every `.idl`
/// file in `$CARGO_MANIFEST_DIR/idl` (sorted by name).
pub fn GenerateForCrate() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    let directory = std::path::Path::new(&manifest).join("idl");
    println!("cargo:rerun-if-changed={}", directory.display());
    let mut files: Vec<_> = std::fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("webidl_codegen: {}: {error}", directory.display()))
        .map(|entry| entry.expect("idl directory entry").path())
        .filter(|path| path.extension().is_some_and(|e| e == "idl"))
        .collect();
    files.sort();
    let texts: Vec<(String, String)> = files
        .iter()
        .map(|path| {
            println!("cargo:rerun-if-changed={}", path.display());
            let name = path
                .file_name()
                .expect("idl file name")
                .to_string_lossy()
                .into_owned();
            let text = std::fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("webidl_codegen: {}: {error}", path.display()));
            (name, text)
        })
        .collect();
    let sources: Vec<Source<'_>> = texts
        .iter()
        .map(|(file, text)| Source { file, text })
        .collect();
    let code = Generate(&sources, &Options::default());
    let target = std::path::Path::new(&out).join("webidl.rs");
    std::fs::write(&target, code)
        .unwrap_or_else(|error| panic!("webidl_codegen: {}: {error}", target.display()));
}

#[cfg(test)]
mod tests;
