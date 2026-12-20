//! The bytecode identity of this QuickJS translation.
//!
//! JS_WriteObject's bytecode is only readable by the exact engine that wrote
//! it: QuickJS checks BC_VERSION, but the Rust translation can change opcode
//! tables, atom lists or the object layout without touching that constant.
//! A persisted code cache (the embedder's `Code Cache/js`) therefore tags its
//! entries with a digest of this crate's sources and enabled features, as V8
//! tags its code cache with its version hash and flag hash
//! (v8/src/snapshot/code-serializer.cc SerializedCodeData::SourceHash /
//! FlagList::Hash). Any change to the engine sources invalidates every entry.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

// FNV-1a, 64 bit: deterministic across hosts and toolchains (std's hashers
// are not guaranteed stable between Rust releases).
fn fnv(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash ^= u64::from(*byte);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let source = root.join("src");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");
    let mut files = Vec::new();
    collect(&source, &mut files);
    files.sort();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for file in &files {
        let relative = file
            .strip_prefix(&source)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        fnv(&mut hash, relative.as_bytes());
        fnv(&mut hash, &[0]);
        if let Ok(bytes) = fs::read(file) {
            fnv(&mut hash, &bytes);
        }
        fnv(&mut hash, &[0]);
    }
    let mut features = env::vars()
        .filter_map(|(name, _)| name.strip_prefix("CARGO_FEATURE_").map(str::to_owned))
        .collect::<Vec<_>>();
    features.sort();
    for feature in &features {
        fnv(&mut hash, feature.as_bytes());
        fnv(&mut hash, &[0]);
    }
    let release = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    println!("cargo:rustc-env=RECHROM_QUICKJS_BYTECODE_IDENTITY=quickjs-{release}-{hash:016x}");
}
