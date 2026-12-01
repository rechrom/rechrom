// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/html/canvas and modules/canvas/htmlcanvas
// at the pinned revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; each
// file's header names its webidl_codegen adaptations) into
// $OUT_DIR/webidl.rs and the bootstrap installation of HTMLCanvasElement
// into $OUT_DIR/webidl.js.
//
// `native` members are implemented by `bindings::CanvasElementBinding`:
// width / height reflection (html_canvas_element.cc) and getContext, whose
// arguments the generated bootstrap converts (contextId, then the
// [PermissiveDictionaryConversion] CanvasContextCreationAttributes subset,
// which crosses as its `desynchronized` slot). getContext's WebGL branch is
// the webgl area's context factory, which the binding reaches through the
// `CanvasRenderingContextFactories` port the facade implements (Blink's
// HTMLCanvasElement reaches the factories modules register; areas never
// call areas). The [RuntimeEnabled] CanvasDrawElement / CanvasHDR members
// stay unbound, as Blink installs no member of a disabled feature.
// The [HTMLConstructor] constructor is generated (constructHTMLElement).
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[Binding {
        interface: "HTMLCanvasElement",
        native: &["width", "height", "getContext"],
        host: &[],
    }]);
}
