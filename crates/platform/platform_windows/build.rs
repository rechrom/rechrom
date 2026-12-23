#[cfg(feature = "desktop")]
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=src/native_drag_win.cpp");
    cc::Build::new()
        .cpp(true)
        .file("src/native_drag_win.cpp")
        .std("c++17")
        .compile("rechrom_native_drag");
    for library in ["ole32", "uuid", "shell32", "shlwapi", "gdi32", "user32"] {
        println!("cargo:rustc-link-lib={library}");
    }
}

#[cfg(not(feature = "desktop"))]
fn main() {}
