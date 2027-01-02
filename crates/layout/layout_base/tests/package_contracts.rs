//! Layout package contracts: lifecycle and algorithm trace names are declared
//! only by their owner package, and performance owners keep their identity.

use std::path::{Path, PathBuf};

fn manifest_section_value<'a>(contents: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut current = "";
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            current = &line[1..line.len() - 1];
            continue;
        }
        if current != section {
            continue;
        }
        let Some((candidate, value)) = line.split_once('=') else {
            continue;
        };
        if candidate.trim() == key {
            return value.trim().strip_prefix('"')?.strip_suffix('"');
        }
    }
    None
}

fn is_performance_owner(name: &str) -> bool {
    name.starts_with("layout_algo_")
        || matches!(name, "fieldset_layout" | "form_controls" | "list_markers" | "float_placement" | "shape_outside" | "out_of_flow" | "simplified_oof" | "inline_layout" | "inline_formatting" | "line_layout" | "block_layout" | "block_flow" | "multicol_layout" | "column_content" | "paged_layout" | "page_container" | "page_area" | "fragment_repeater" | "flex_layout" | "grid_layout" | "grid_lanes_layout" | "mathml_layout" | "replaced_layout" | "table_layout" | "table_row" | "table_section")
}

fn rust_sources(directory: &Path, output: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).expect("read Layout package directory") {
        let entry = entry.expect("read Layout package entry");
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "target") {
                continue;
            }
            rust_sources(&path, output);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            output.push(path);
        }
    }
}

#[test]
fn lifecycle_trace_names_are_declared_only_by_their_owner_package() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("layout package root");
    let mut sources = Vec::new();
    rust_sources(root, &mut sources);
    // (trace-name prefix, the only source path allowed to declare it).
    let owners = [
        // The former `layout_invalidation` and `layout_reuse` crates are base
        // modules that keep their trace names. Invalidation spans are also
        // recorded by the base tree-update phases (`layout_invalidation.NodeInput.*`).
        ("layout_invalidation", Path::new("layout_base")),
        ("layout_reuse", Path::new("layout_base/src/layout_reuse")),
        // `layout_fragment.` is the historical category of fragment
        // publication and Paint-sidecar work. Fragments are base now and
        // that package is gone, but recorded traces, DevTools owner
        // attribution and the diagnostics phase map keep the name, so its
        // phases are declared only by base's `layout_commit/fragment_trace.rs`.
        (
            "layout_fragment",
            Path::new("layout_base/src/layout_commit/fragment_trace.rs"),
        ),
        // The former `layout_commit` crate is the base `layout_commit`
        // module; it keeps its trace names.
        ("layout_commit", Path::new("layout_base/src/layout_commit")),
    ];
    let mut violations = Vec::new();
    for source in sources {
        let relative = source.strip_prefix(root).expect("relative Layout source");
        let contents = std::fs::read_to_string(&source).expect("read Layout source");
        for (owner, allowed) in owners {
            if contents.contains(&format!("\"{owner}.")) && !relative.starts_with(allowed) {
                violations.push(format!(
                    "{} declares {owner} trace names",
                    relative.display()
                ));
            }
        }
    }
    assert!(
        violations.is_empty(),
        "lifecycle trace ownership violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn algorithm_trace_names_are_declared_only_by_their_owner_package() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("layout package root");
    let mut sources = Vec::new();
    rust_sources(root, &mut sources);
    let mut violations = Vec::new();
    for source in sources {
        let relative = source.strip_prefix(root).expect("relative Layout source");
        let contents = std::fs::read_to_string(&source).expect("read Layout source");
        let package = source
            .ancestors()
            .find(|path| path.join("Cargo.toml").is_file())
            .and_then(Path::file_name)
            .and_then(|name| name.to_str());
        for line in contents.lines() {
            for literal in line.split('"').skip(1).step_by(2) {
                let Some((owner, _)) = literal.split_once('.') else {
                    continue;
                };
                // Source paths in ownership-contract fixtures can start with an
                // algorithm package name as well. They are not trace literals.
                if !is_performance_owner(owner) || owner.contains('/') {
                    continue;
                }
                if owner.ends_with("_test") {
                    continue;
                }
                if package != Some(owner) {
                    violations.push(format!(
                        "{} declares {owner} trace names",
                        relative.display()
                    ));
                }
            }
        }
    }
    assert!(
        violations.is_empty(),
        "algorithm trace ownership violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn performance_owner_identity_matches_directory_and_dependency_key() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("layout package root");
    let mut pending = vec![root.to_owned()];
    let mut manifests = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).expect("read Layout package directory") {
            let path = entry.expect("read Layout package entry").path();
            if !path.is_dir() || path.ends_with("target") {
                continue;
            }
            if path.join("Cargo.toml").is_file() {
                manifests.push(path.join("Cargo.toml"));
            } else {
                pending.push(path);
            }
        }
    }
    manifests.sort();

    let mut violations = Vec::new();
    for manifest_path in &manifests {
        let owner = manifest_path
            .parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        if !is_performance_owner(owner) {
            continue;
        }
        let contents =
            std::fs::read_to_string(manifest_path).expect("read performance owner manifest");
        let package_name = manifest_section_value(&contents, "package", "name");
        if package_name != Some(owner) {
            violations.push(format!(
                "{owner}/Cargo.toml declares package {package_name:?}"
            ));
        }
        if let Some(library_name) = manifest_section_value(&contents, "lib", "name") {
            if library_name != owner {
                violations.push(format!(
                    "{owner}/Cargo.toml overrides its library name as {library_name}"
                ));
            }
        }
    }

    for manifest_path in manifests {
        let contents = std::fs::read_to_string(&manifest_path).expect("read Layout manifest");
        for raw_line in contents.lines() {
            let line = raw_line.trim();
            let Some((dependency_key, declaration)) = line.split_once('=') else {
                continue;
            };
            let Some(path_start) = declaration.find("path = \"") else {
                continue;
            };
            let path_value = &declaration[path_start + "path = \"".len()..];
            let Some(path_end) = path_value.find('"') else {
                continue;
            };
            let Some(target) = Path::new(&path_value[..path_end])
                .file_name()
                .map(|value| value.to_string_lossy())
            else {
                continue;
            };
            if !is_performance_owner(&target) {
                continue;
            }
            let dependency_key = dependency_key.trim();
            if dependency_key != target {
                violations.push(format!(
                    "{} aliases performance owner {target} as {dependency_key}",
                    manifest_path
                        .strip_prefix(root)
                        .expect("relative manifest path")
                        .display()
                ));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "performance owner identity violations:\n{}",
        violations.join("\n")
    );
}
