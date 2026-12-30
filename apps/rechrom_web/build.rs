// Observe C calls at the final WASI link, including Rust System, worker
// stacks and libraries that call libc directly. No other host is affected.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("wasi") {
        for f in [
            "malloc",
            "calloc",
            "realloc",
            "free",
            "aligned_alloc",
            "posix_memalign",
        ] {
            println!("cargo:rustc-link-arg-cdylib=--wrap={f}");
        }
    }
}
