//! Main/impl compositor split guard.
//!
//! `layerize` is the main-thread half and never depends on `compositor`.
//! The impl half may name only `layerize_commit` (the
//! commit vocabulary package), never the `layerize` facade,
//! `layerize_host`, `layerize_paint`, `layerize_compositing` or
//! `layerize_layer_tree` (whose layer types it
//! names through the `layerize_commit` re-exports), and
//! must not name Blink paint property nodes, which stay on the main thread.
//! Cargo cannot express either rule, so this scans manifests and sources.
//!
//! The S4 package classification
//! extends this: every package under `crates/compositor/` and
//! `crates/layerize/` is a cc shared value root, an impl package, a main
//! package or a facade, and dependencies follow the class.

use std::path::{Path, PathBuf};

const PAINT_PROPERTY_NODES: &[&str] = &[
    "TransformPaintPropertyNode",
    "ClipPaintPropertyNode",
    "EffectPaintPropertyNode",
    "ScrollPaintPropertyNode",
];

/// Compositor files that still hold main-half code naming paint property
/// nodes. Each entry moves into `layerize` in stage S1a; remove it then.
/// Do not add entries.
const PROPERTY_NODE_ALLOWED: &[&str] = &[];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if !matches!(name.as_ref(), "target" | ".git" | ".claude") {
                files(&path, out);
            }
        } else if name.ends_with(".rs") || name == "Cargo.toml" {
            out.push(path);
        }
    }
}

fn relative(path: &Path) -> String {
    path.strip_prefix(root())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Code text of a line: `//` comments carry source citations, not paths.
fn code(line: &str) -> &str {
    line.split("//").next().unwrap_or("")
}

#[test]
fn layerize_does_not_depend_on_compositor() {
    let manifest = std::fs::read_to_string(root().join("crates/layerize/layerize/Cargo.toml")).unwrap();
    let violations: Vec<_> = manifest
        .lines()
        .map(|line| line.split('#').next().unwrap_or(""))
        .filter(|line| {
            let key = line.trim_start();
            key.starts_with("compositor ")
                || key.starts_with("compositor=")
                || line.contains("package = \"compositor\"")
                || line.contains("path = \"../../compositor\"")
        })
        .collect();
    assert!(
        violations.is_empty(),
        "layerize must not depend on the compositor facade: {violations:?}"
    );
}

#[test]
fn compositor_names_only_the_commit_vocabulary() {
    let mut found = Vec::new();
    files(&root().join("crates/compositor"), &mut found);
    assert!(!found.is_empty(), "no compositor sources found");
    let mut violations = Vec::new();
    let internals: Vec<_> = CLASSIFICATION
        .iter()
        .filter(|(name, kind)| matches!(kind, Main | MainFacade) && *name != "layerize_commit")
        .map(|(name, _)| format!("{name}::"))
        .collect();
    for path in found {
        let relative = relative(&path);
        // The main compositor calls the public layerize facade. Internal
        // layerization packages and paint property nodes stay private.
        let main = relative.starts_with("crates/compositor/main_compositor/");
        let text = std::fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            let line = code(line);
            for prefix in &internals {
                if main && prefix == "layerize::" {
                    continue;
                }
                for (index, _) in line.match_indices(prefix.as_str()) {
                    let preceded = line[..index]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_');
                    if !preceded {
                        violations.push(format!("{relative}:{}: {}", number + 1, line.trim()));
                    }
                }
            }
            if !PROPERTY_NODE_ALLOWED.contains(&relative.as_str()) {
                for node in PAINT_PROPERTY_NODES {
                    if line.contains(node) {
                        violations.push(format!("{relative}:{}: {node}", number + 1));
                    }
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "the impl compositor may use only layerize_commit and no paint property nodes:\n{}",
        violations.join("\n")
    );
}

#[test]
fn property_node_allowance_has_no_stale_entries() {
    for entry in PROPERTY_NODE_ALLOWED {
        let path = root().join(entry);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            PAINT_PROPERTY_NODES.iter().any(|node| text.contains(node)),
            "{entry} no longer names a paint property node; remove it from the allowance"
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// cc/gfx/viz values and algorithms both sides use; no lifecycle.
    Shared,
    /// Code only LayerTreeHostImpl, ProxyImpl, the Scheduler, tiles, raster
    /// or draw run.
    Impl,
    /// Code only the main thread runs (LayerTreeHost, Blink layerization).
    Main,
    /// The impl side's Page-facing engine package.
    ImplFacade,
    /// The Layerize API for the main thread.
    MainFacade,
    /// The local root's main compositor uses the public Layerize API.
    MainCompositor,
}

use Class::*;

/// The S4 classification. Every
/// package whose manifest lives under crates/compositor/ or crates/layerize/
/// appears exactly once.
const CLASSIFICATION: &[(&str, Class)] = &[
    ("scroll_snap", Shared),
    ("scroll_animation", Shared),
    ("compositor_tree", Shared),
    ("compositor_animation", Shared),
    ("compositor_values", Shared),
    ("cc_paint", Shared),
    ("cc_raster", Shared),
    // cc/base (MathUtil, Region): Viz and the renderer name it too.
    ("cc_base", Shared),
    ("compositor_trees", Impl),
    ("compositor_layers", Impl),
    ("compositor_input", Impl),
    ("compositor_draw", Impl),
    ("compositor_scheduler", Impl),
    ("compositor_tile", Impl),
    ("compositor_resource", Impl),
    ("compositor_raster", Impl),
    ("compositor", ImplFacade),
    ("main_compositor", MainCompositor),
    // The main cc layer tree, LayerTreeHost, CommitState and AnimationHost.
    // Main, not Shared: the impl side reaches it only through the
    // `layerize_commit` re-exports (impl_side_does_not_depend_on_main).
    ("layerize_layer_tree", Main),
    // The commit vocabulary over it (the only package the impl side names),
    // and Blink platform/graphics/compositing.
    ("layerize_commit", Main),
    ("layerize_layer_update", Main),
    ("layerize_commit_preparation", Main),
    ("layerize_host", Main),
    ("layerize_picture_recording", Main),
    ("layerize_scrollbar_raster", Main),
    ("layerize_paint", Main),
    ("layerize_compositing", Main),
    ("layerize", MainFacade),
];

/// Non-compositor value crates a shared root may name (gfx geometry, tracing,
/// Skia values, base types, image and canvas values, viz frame values).
const SHARED_ROOT_VALUE_DEPENDENCIES: &[&str] =
    &[
        "paint_artifact",
        "paint_skia",
        "paint_input_types",
        "browser_tracing",
        "skia",
        "foundation",
        // ui/gfx values (geometry, transform facets, colour spaces).
        "gfx",
        "image_resource",
        // Canvas frame and child-record values (value roots since 22dd614a).
        "canvas_resource",
        "canvas_record",
        // components/viz/common values (cc_raster names the viz resources).
        "viz_common",
    ];

struct Manifest {
    path: String,
    package: String,
    dependencies: Vec<String>,
}

fn manifests() -> Vec<Manifest> {
    let mut found = Vec::new();
    for dir in ["crates", "apps"] {
        files(&root().join(dir), &mut found);
    }
    let mut out = Vec::new();
    for path in found {
        if path.file_name().is_some_and(|name| name == "Cargo.toml") {
            let text = std::fs::read_to_string(&path).unwrap();
            if let Some(package) = package_name(&text) {
                out.push(Manifest {
                    path: relative(&path),
                    package,
                    dependencies: dependencies(&text),
                });
            }
        }
    }
    assert!(!out.is_empty(), "no manifests found under {}", root().display());
    out
}

fn string_value(line: &str, key: &str) -> Option<String> {
    let rest = line.split_once(key)?.1.trim_start().strip_prefix('=')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    Some(rest.split('"').next()?.to_string())
}

/// `[package] name` of a manifest; `None` for a virtual workspace manifest.
fn package_name(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
        } else if in_package && line.starts_with("name") {
            return string_value(line, "name");
        }
    }
    None
}

/// Package names of `[dependencies]`, `[dev-dependencies]` and
/// `[build-dependencies]` (also target-specific and `[dependencies.<name>]`
/// tables), resolving `package = "..."` renames.
fn dependencies(text: &str) -> Vec<String> {
    const KINDS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
    let mut out = Vec::new();
    let mut in_list = false;
    let mut table: Option<String> = None;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            out.extend(table.take());
            let header = line.trim_matches(|c| c == '[' || c == ']');
            in_list = KINDS
                .iter()
                .any(|kind| header == *kind || header.ends_with(&format!(".{kind}")));
            table = KINDS
                .iter()
                .find_map(|kind| header.strip_prefix(&format!("{kind}.")))
                .map(str::to_string);
            continue;
        }
        if let Some(name) = table.as_mut() {
            if let Some(package) = line.starts_with("package").then(|| string_value(line, "package")).flatten() {
                *name = package;
            }
        } else if in_list {
            let Some((key, value)) = line.split_once('=') else { continue };
            let key = key.trim().trim_matches('"').to_string();
            out.push(string_value(value, "package").unwrap_or(key));
        }
    }
    out.extend(table);
    out
}

fn class(package: &str) -> Option<Class> {
    CLASSIFICATION
        .iter()
        .find(|(name, _)| *name == package)
        .map(|(_, class)| *class)
}

fn in_compositor_family(path: &str) -> bool {
    path.starts_with("crates/compositor/") || path.starts_with("crates/layerize/")
}

#[test]
fn every_compositor_package_is_classified() {
    let manifests = manifests();
    let mut violations = Vec::new();
    for manifest in manifests.iter().filter(|m| in_compositor_family(&m.path)) {
        match class(&manifest.package) {
            None => violations.push(format!(
                "{}: `{}` is not classified",
                manifest.path, manifest.package
            )),
            Some(MainCompositor) if manifest.path != "crates/compositor/main_compositor/Cargo.toml" => {
                violations.push(format!("{}: main compositor must live in its own package", manifest.path))
            }
            Some(Main | MainFacade) if !manifest.path.starts_with("crates/layerize/") => {
                violations.push(format!(
                    "{}: main package `{}` must live under crates/layerize/",
                    manifest.path, manifest.package
                ))
            }
            Some(_) => {}
        }
    }
    for (package, _) in CLASSIFICATION {
        let count = manifests
            .iter()
            .filter(|m| in_compositor_family(&m.path) && m.package == *package)
            .count();
        if count != 1 {
            violations.push(format!(
                "classified `{package}` has {count} manifests in the compositor family"
            ));
        }
    }
    assert!(violations.is_empty(), "S4 classification:\n{}", violations.join("\n"));
}

#[test]
fn main_side_depends_only_on_shared_roots() {
    let mut violations = Vec::new();
    for manifest in manifests() {
        let Some(owner @ (Main | MainFacade | MainCompositor)) = class(&manifest.package) else {
            continue;
        };
        for dependency in &manifest.dependencies {
            // Only a direct parent may assemble a concrete leaf. A valid
            // topological order alone would allow the facade to bypass it.
            let parent = match dependency.as_str() {
                "layerize_layer_update" | "layerize_commit_preparation" => Some("layerize_host"),
                "layerize_picture_recording" | "layerize_scrollbar_raster" => Some("layerize_paint"),
                "layerize_layer_tree" => Some("layerize_commit"),
                _ => None,
            };
            if let Some(parent) = parent {
                if manifest.package != parent {
                    violations.push(format!(
                        "{}: reach {dependency} through {parent}", manifest.path
                    ));
                }
            }
            let Some(other) = class(dependency) else { continue };
            let allowed = match owner {
                MainCompositor => matches!(other, Shared | MainFacade),
                _ => matches!(other, Shared | Main),
            };
            if !allowed {
                violations.push(format!(
                    "{}: `{}` depends on `{dependency}` ({other:?})",
                    manifest.path, manifest.package
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "main compositor must use the Layerize facade and shared roots; Layerize must stay independent of both compositors:\n{}",
        violations.join("\n")
    );
}

#[test]
fn shared_roots_do_not_depend_on_impl() {
    let mut violations = Vec::new();
    for manifest in manifests() {
        if class(&manifest.package) != Some(Shared) {
            continue;
        }
        for dependency in &manifest.dependencies {
            let ok = match class(dependency) {
                Some(Shared) => true,
                Some(_) => false,
                // PaintOpBuffer uses the tracked allocator (48488c53).
                // Scroll offsets and render surfaces use FlatMap and StableSort (91da9ce1).
                None => SHARED_ROOT_VALUE_DEPENDENCIES.contains(&dependency.as_str())
                    || matches!(
                        (manifest.package.as_str(), dependency.as_str()),
                        ("cc_paint", "memory_allocator") | ("compositor_tree", "base_containers")
                    ),
            };
            if !ok {
                violations.push(format!(
                    "{}: `{}` depends on `{dependency}`",
                    manifest.path, manifest.package
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "cc shared roots may depend only on shared roots and value crates:\n{}",
        violations.join("\n")
    );
}

#[test]
fn impl_side_does_not_depend_on_main() {
    let mut violations = Vec::new();
    for manifest in manifests() {
        if !matches!(class(&manifest.package), Some(Impl | ImplFacade)) {
            continue;
        }
        for dependency in &manifest.dependencies {
            let main = matches!(class(dependency), Some(Main | MainFacade | MainCompositor));
            // The commit vocabulary package; sources name it as layerize_commit
            // (compositor_names_only_the_commit_vocabulary). compositor_input
            // reads LayerTreeSettings and ScrollNode through it (InputHandler).
            let commit = matches!(
                manifest.package.as_str(),
                "compositor" | "compositor_trees" | "compositor_layers" | "compositor_input"
            )
                && dependency == "layerize_commit";
            if main && !commit {
                violations.push(format!(
                    "{}: `{}` depends on `{dependency}`",
                    manifest.path, manifest.package
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "impl packages must not depend on main packages:\n{}",
        violations.join("\n")
    );
}

#[test]
fn outside_crates_use_only_shared_roots_or_facades() {
    let mut violations = Vec::new();
    for manifest in manifests() {
        if in_compositor_family(&manifest.path) {
            continue;
        }
        for dependency in &manifest.dependencies {
            if matches!(class(dependency), Some(Impl | Main)) {
                violations.push(format!(
                    "{}: `{}` depends on `{dependency}`",
                    manifest.path, manifest.package
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "crates outside the compositor family may use only cc shared roots or a facade:\n{}",
        violations.join("\n")
    );
}
