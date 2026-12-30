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
    Write(None, false, &[], &[], |_| {});
}

/// build.rs entry point for an area that installs its interfaces through
/// the generated bootstrap: only `bindings` are bound (see [`Binding`]).
pub fn GenerateBindings(bindings: &[Binding]) {
    GenerateBindingsWithModules(bindings, &[]);
}

/// Emit separate, linkable pairs of IDL tables and bootstrap scripts from
/// the same IDL model. A module ("FOO", bindings) owns FOO_INTERFACES
/// and FOO_BOOTSTRAP_SOURCE. Shared types and dictionaries are generated
/// once. Base interfaces must be installed before extensions.
pub fn GenerateBindingsWithModules(core: &[Binding], modules: &[(&str, &[Binding])]) {
    GenerateSelectedModules(core, modules, |_| {});
}

/// Select members and interfaces before splitting the generated registries.
pub fn GenerateSelectedModules(
    core: &[Binding],
    modules: &[(&str, &[Binding])],
    select: impl FnOnce(&mut model::Model),
) {
    GenerateGroups(core, modules, &[], false, select);
}

fn GenerateGroups(
    core: &[Binding],
    modules: &[(&str, &[Binding])],
    partials: &[(&str, &[Binding])],
    reflect: bool,
    select: impl FnOnce(&mut model::Model),
) {
    let mut bindings = core.to_vec();
    for (_, group) in modules {
        for binding in *group {
            assert!(
                !bindings.iter().any(|b| b.interface == binding.interface),
                "duplicate interface in installation groups: {}", binding.interface
            );
            bindings.push(*binding);
        }
    }
    // Native partial members share the interface's Rust trait and dispatch.
    // Only their JS installation belongs to the optional group.
    for (_, group) in partials {
        for partial in *group {
            if partial.native.is_empty() {
                continue;
            }
            let base = bindings.iter_mut().find(|b| b.interface == partial.interface)
                .expect("partial interface requires a registered base");
            assert!(partial.native.iter().all(|m| !base.native.contains(m) && !base.host.contains(m)),
                "duplicate native partial member on {}", partial.interface);
            base.native = if base.native.is_empty() {
                partial.native
            } else {
                Box::leak([base.native, partial.native].concat().into_boxed_slice())
            };
        }
    }
    Write(Some(bindings), reflect, modules, partials, select);
}

/// [`GenerateBindings`] with the [Reflect] default methods (see
/// [`Options::reflect`]): the area implements `R::Reflection` for its
/// element receiver.
pub fn GenerateReflectingBindings(bindings: &[Binding]) {
    GenerateReflectingBindingsWithPartials(bindings, &[], &[]);
}

/// Split optional HTML interfaces and members while keeping reflected
/// attributes on the same element binding.
pub fn GenerateReflectingBindingsWithPartials(
    core: &[Binding],
    modules: &[(&str, &[Binding])],
    partials: &[(&str, &[Binding])],
) {
    GenerateGroups(core, modules, partials, true, |_| {});
}

/// Select the surface of an area's interfaces before computing member
/// indices. Dispatch, registration and bootstrap must use the same model.
pub fn GenerateBindingsWithSelection(bindings: &[Binding], select: impl FnOnce(&mut model::Model)) {
    Write(Some(bindings.to_vec()), false, &[], &[], select);
}

/// Generate optional members on existing prototypes. Their installer
/// shares the core IDL member indices and the normal argument conversions.
pub fn GenerateBindingsWithPartials(
    core: &[Binding],
    modules: &[(&str, &[Binding])],
    partials: &[(&str, &[Binding])],
) {
    GenerateGroups(core, modules, partials, false, |_| {});
}

fn Write(
    bindings: Option<Vec<Binding>>,
    reflect: bool,
    modules: &[(&str, &[Binding])],
    partials: &[(&str, &[Binding])],
    select: impl FnOnce(&mut model::Model),
) {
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
    let mut model = model::Lower(&sources);
    select(&mut model);
    let mut code = emit::Declarations(&model, &options);
    for (name, bindings) in partials {
        let js = emit_js::EmitPartials(&model, bindings);
        code.push_str(&format!("pub static {name}_BOOTSTRAP_SOURCE: &str = {js:?};\n"));
    }
    let mut install = |model: &model::Model, prefix: &str| {
        emit::Registry(&mut code, model, prefix);
        let js = if generate_js {
            emit_js::EmitJSWithPartials(model, &options, partials)
        } else {
            String::new()
        };
        let file = format!("{prefix}webidl.js");
        let target = std::path::Path::new(&out).join(&file);
        std::fs::write(&target, js)
            .unwrap_or_else(|error| panic!("webidl_codegen: {}: {error}", target.display()));
        code.push_str(&format!(
            "pub static {prefix}BOOTSTRAP_SOURCE: &str = include_str!(concat!(env!(\"OUT_DIR\"), \"/{file}\"));\n"
        ));
    };
    for (name, bindings) in modules {
        let selected = |i: &model::Interface| bindings.iter().any(|b| b.interface == i.name);
        let mut module = model.clone();
        module.interfaces.retain(selected);
        module.callback_interface_constants.clear();
        model.interfaces.retain(|i| !selected(i));
        install(&module, &format!("{name}_"));
    }
    install(&model, "");
    let target = std::path::Path::new(&out).join("webidl.rs");
    std::fs::write(&target, code)
        .unwrap_or_else(|error| panic!("webidl_codegen: {}: {error}", target.display()));
}

#[cfg(test)]
mod tests;
