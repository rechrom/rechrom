#[cfg(feature = "desktop")]
fn desktop() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-changed=src/display.m");
    println!("cargo:rerun-if-changed=src/devtools_window.m");
    println!("cargo:rerun-if-changed=src/native_clipboard.m");
    println!("cargo:rerun-if-changed=src/native_drag.m");
    println!("cargo:rerun-if-changed=src/native_keyboard_modifiers.m");
    println!("cargo:rerun-if-changed=src/native_kill_ring.m");
    cc::Build::new()
        .file("src/display.m")
        .file("src/devtools_window.m")
        .file("src/native_drag.m")
        .file("src/native_kill_ring.m")
        .file("src/native_keyboard_modifiers.m")
        .file("src/native_clipboard.m")
        .flag("-fobjc-arc")
        .compile("browser_devtools_window");
    println!("cargo:rustc-link-lib=framework=AppKit");
    println!("cargo:rustc-link-lib=framework=WebKit");
    println!("cargo:rustc-link-lib=framework=UniformTypeIdentifiers");
}

#[cfg(not(feature = "desktop"))]
fn desktop() {}

fn main() {
    desktop();
    println!("cargo:rerun-if-changed=src/macos_video_frame_decoder.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/macos_video_frame_decoder.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .compile("image_decoder_macos_video_frame");
        println!("cargo:rustc-link-lib=framework=AVFoundation");
        println!("cargo:rustc-link-lib=framework=CoreMedia");
        println!("cargo:rustc-link-lib=framework=CoreVideo");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
}
