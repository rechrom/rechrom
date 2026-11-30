// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/css at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; css_style_declaration.idl and
// font_face_set.idl are trimmed where marked "Rechrom") into
// $OUT_DIR/webidl.rs.
fn main() {
    webidl_codegen::GenerateForCrate();
}
