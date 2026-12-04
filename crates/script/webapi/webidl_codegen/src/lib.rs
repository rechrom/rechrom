//! WebIDL code generator for the WebAPI area crates (the Rechrom
//! counterpart of Blink bindings/scripts/bind_gen, which generates
//! v8_<interface>.cc from the same .idl files).
//!
//! An area crate copies Chromium's pinned `.idl` files into its `idl/`
//! directory and calls [`GenerateForCrate`] (or [`GenerateBindings`], which
//! names the members it binds) from its build.rs. The generator parses them
//! with `weedle2`, merges partials and mixins, validates every extended
//! attribute (unknown ones fail the build) and writes
//!
//! - `$OUT_DIR/webidl.rs`, which the crate includes with
//!   `include!(concat!(env!("OUT_DIR"), "/webidl.rs"))`. Per bound
//!   interface: `trait <Name>Impl` (attribute getters `data()`, setters
//!   `setData(value)`, operations and constructors with IDL argument and
//!   return types mapped to Rust, each returning `IDLResult<T>`) and
//!   `fn Dispatch<Name>(imp, operation, member, arguments)` (argument
//!   checks, IDL conversions, overload selection, the call, the result or
//!   exception); per interface `static <Name>_INTERFACE: IDLInterfaceEntry`
//!   (name, inheritance, includes, exposure, member table); a struct with
//!   reader/writer per dictionary, a Rust enum per enumeration, and
//!   `static INTERFACES`;
//! - `$OUT_DIR/webidl.js`, the bound interfaces' interface objects and
//!   member installation for the realm's DOM bootstrap (`emit_js`),
//!   exposed by `webidl.rs` as `BOOTSTRAP_SOURCE`.
#![allow(non_snake_case)]

pub mod emit;
pub mod emit_js;
pub mod extended_attributes;
pub mod model;

pub use emit::{Binding, Options};
pub use model::Source;

/// Generate the Rust bindings for `sources`.
pub fn Generate(sources: &[Source<'_>], options: &Options) -> String {
    let model = model::Lower(sources);
    emit::Emit(&model, options)
}

/// Generate the bootstrap JavaScript for `sources`.
pub fn GenerateJS(sources: &[Source<'_>], options: &Options) -> String {
    let model = model::Lower(sources);
    emit_js::EmitJS(&model, options)
}

/// build.rs entry point: every member of every interface in
/// `$CARGO_MANIFEST_DIR/idl` is bound natively; no bootstrap JavaScript is
/// generated (the area's interfaces stay hand-written in the bootstrap).
pub fn GenerateForCrate() {
    Write(None, false);
}

/// build.rs entry point for an area that installs its interfaces through
/// the generated bootstrap: only `bindings` are bound (see [`Binding`]).
pub fn GenerateBindings(bindings: &[Binding]) {
    Write(Some(bindings.to_vec()), false);
}

/// [`GenerateBindings`] with the [Reflect] default methods (see
/// [`Options::reflect`]): the area implements `R::Reflection` for its
/// element receiver.
pub fn GenerateReflectingBindings(bindings: &[Binding]) {
    Write(Some(bindings.to_vec()), true);
}

fn Write(bindings: Option<Vec<Binding>>, reflect: bool) {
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
    let generate_js = bindings.is_some();
    let options = Options {
        bindings,
        reflect,
        ..Options::default()
    };
    let model = model::Lower(&sources);
    let mut code = emit::Emit(&model, &options);
    let js = if generate_js {
        emit_js::EmitJS(&model, &options)
    } else {
        String::new()
    };
    let js_target = std::path::Path::new(&out).join("webidl.js");
    std::fs::write(&js_target, js)
        .unwrap_or_else(|error| panic!("webidl_codegen: {}: {error}", js_target.display()));
    code.push_str(
        "/// The generated bootstrap JavaScript of the bound interfaces (empty\n/// when the area binds none through the generated bootstrap).\npub static BOOTSTRAP_SOURCE: &str = include_str!(concat!(env!(\"OUT_DIR\"), \"/webidl.js\"));\n",
    );
    let target = std::path::Path::new(&out).join("webidl.rs");
    std::fs::write(&target, code)
        .unwrap_or_else(|error| panic!("webidl_codegen: {}: {error}", target.display()));
}

#[cfg(test)]
mod tests;
