// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/modules/webgpu at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) into $OUT_DIR/webidl.rs and the
// bootstrap installation of the bound interfaces into $OUT_DIR/webidl.js.
//
// Only GPU is bound, natively (`bindings::GPUBinding`): requestAdapter and
// getPreferredCanvasFormat. Navigator.gpu (navigator_gpu.idl, a mixin of the
// window area's Navigator) is a host member of webapi_window's Navigator
// that the facade answers with the Window store's one GPU.
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[Binding {
        interface: "GPU",
        native: &["requestAdapter", "getPreferredCanvasFormat"],
        host: &[],
    }]);
}
