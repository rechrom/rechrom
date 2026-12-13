// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/core/html/canvas, modules/canvas/htmlcanvas,
// modules/canvas/canvas2d and core/geometry at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; each file's header names its
// webidl_codegen adaptations) into $OUT_DIR/webidl.rs and the bootstrap
// installation of HTMLCanvasElement and Path2D into $OUT_DIR/webidl.js.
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
//
// Path2D (path_2d.idl and the CanvasPath mixin of canvas_path.idl) is bound
// natively by `path_2d::Path2DBinding` over the canvas engine's Path2D
// (`canvas::path_2d`): the constructors, addPath and every CanvasPath
// member. Its objects are wrappers of the Window's store.
use webidl_codegen::Binding;

fn main() {
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "HTMLCanvasElement",
            native: &["width", "height", "getContext"],
            host: &[],
        },
        Binding {
            interface: "Path2D",
            native: &[
                "constructor", "addPath", "closePath", "moveTo", "lineTo", "quadraticCurveTo",
                "bezierCurveTo", "arcTo", "rect", "roundRect", "arc", "ellipse",
            ],
            host: &[],
        },
    ]);
}
