// Wrap libc calls only in the browser reactor. The independent DevTools
// reactor keeps its own WASI imports.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("wasi") {
        for f in [
            "malloc",
            "calloc",
            "realloc",
            "free",
            "aligned_alloc",
            "posix_memalign",
            "__wasi_clock_time_get",
        ] {
            println!("cargo:rustc-link-arg-cdylib=--wrap={f}");
        }
    }
}
