// Generate the WebIDL bindings of idl/*.idl (copied verbatim from Chromium
// third_party/blink/renderer/core/dom at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) into $OUT_DIR/webidl.rs.
fn main() {
    webidl_codegen::GenerateForCrate();
}
