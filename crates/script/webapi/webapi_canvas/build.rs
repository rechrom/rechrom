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
// CanvasRenderingContext2D (with its mixins), CanvasGradient, CanvasPattern,
// TextMetrics and ImageData are bound natively by
// canvas_rendering_context_2d over the engine's 2D context; their objects
// are wrappers of the Window's store, like Path2D's.
//
// Path2D (path_2d.idl and the CanvasPath mixin of canvas_path.idl) is bound
// natively by `path_2d::Path2DBinding` over the canvas engine's Path2D
// (`canvas::path_2d`): the constructors, addPath and every CanvasPath
// member. Its objects are wrappers of the Window's store.
use webidl_codegen::Binding;

fn main() {
    let core = &[
        Binding {
            interface: "HTMLCanvasElement",
            native: &["width", "height", "getContext"],
            host: &[],
        },
    ];
    let offscreen = &[
        // OffscreenCanvas (offscreen_canvas.idl, offscreen_canvas_module.idl)
        // is bound natively by `offscreen_canvas::OffscreenCanvasBinding`
        // over the engine's OffscreenCanvas; its EventHandler attributes are
        // the facade's attribute event listeners.
        Binding {
            interface: "OffscreenCanvas",
            native: &[
                "constructor", "width", "height", "transferToImageBitmap",
                "getContext",
            ],
            host: &[],
        },
    ];
    let bitmap = &[
        // ImageBitmap (image_bitmap.idl): `image_bitmap::ImageBitmapBinding`.
        Binding {
            interface: "ImageBitmap",
            native: &["width", "height", "close"],
            host: &[],
        },
        // ImageBitmapRenderingContext (image_bitmap_rendering_context.idl):
        // `image_bitmap_rendering_context::BitmapRendererBinding`.
        Binding {
            interface: "ImageBitmapRenderingContext",
            native: &["canvas", "transferFromImageBitmap"],
            host: &[],
        },
    ];
    let image_data = &[
        Binding {
            interface: "ImageData",
            native: &["constructor", "width", "height", "colorSpace", "data"],
            host: &[],
        },
    ];
    let offscreen_2d = &[
        // OffscreenCanvasRenderingContext2D shares the 2D members (and
        // their native binding, `Canvas2DBinding`) with
        // CanvasRenderingContext2D, as Blink's BaseRenderingContext2D.
        Binding {
            interface: "OffscreenCanvasRenderingContext2D",
            native: CONTEXT_2D_NATIVE,
            host: &[],
        },
    ];
    let context_2d = &[
        Binding {
            interface: "Path2D",
            native: &[
                "constructor", "addPath", "closePath", "moveTo", "lineTo", "quadraticCurveTo",
                "bezierCurveTo", "arcTo", "rect", "roundRect", "arc", "ellipse",
            ],
            host: &[],
        },
        Binding {
            interface: "CanvasRenderingContext2D",
            native: CONTEXT_2D_NATIVE,
            host: &[],
        },
        Binding {
            interface: "CanvasGradient",
            native: &["addColorStop"],
            host: &[],
        },
        Binding {
            interface: "CanvasPattern",
            native: &["setTransform"],
            host: &[],
        },
        Binding {
            interface: "TextMetrics",
            native: &[
                "width", "actualBoundingBoxLeft", "actualBoundingBoxRight",
                "fontBoundingBoxAscent", "fontBoundingBoxDescent", "actualBoundingBoxAscent",
                "actualBoundingBoxDescent", "hangingBaseline", "alphabeticBaseline",
                "ideographicBaseline",
            ],
            host: &[],
        },
    ];
    webidl_codegen::GenerateBindingsWithPartials(
        core,
        &[
            ("IMAGE_DATA", image_data),
            ("IMAGE_BITMAP", bitmap),
            ("OFFSCREEN", offscreen),
            ("OFFSCREEN_2D", offscreen_2d),
            ("CANVAS_2D", context_2d),
        ],
        &[
            ("OFFSCREEN_TRANSFER", &[Binding {
                interface: "HTMLCanvasElement",
                native: &["transferControlToOffscreen"],
                host: &[],
            }]),
            ("CANVAS_ENCODING", &[
                Binding {
                    interface: "HTMLCanvasElement",
                    native: &["toDataURL", "toBlob"],
                    host: &[],
                },
                Binding {
                    interface: "OffscreenCanvas",
                    native: &["convertToBlob"],
                    host: &[],
                },
            ]),
        ],
    );
}

/// The CanvasRenderingContext2D members `canvas_rendering_context_2d::
/// Canvas2DBinding` implements over the canvas engine's
/// CanvasRenderingContext2D (canvas_rendering_context_2d.idl, the
/// BaseRenderingContext2D / Canvas2DRecorderContext / CanvasPath mixins).
/// Not bound: drawFocusIfNeeded, lang, fontKerning, fontStretch,
/// fontVariantCaps, letterSpacing, textRendering, wordSpacing and the
/// [RuntimeEnabled] layer, mesh, HDR and text-cluster members.
const CONTEXT_2D_NATIVE: &[&str] = &[
    "canvas", "getContextAttributes", "isContextLost",
    // BaseRenderingContext2D.
    "fillText", "strokeText", "measureText", "createImageData", "getImageData", "putImageData",
    "font", "textAlign", "textBaseline", "direction",
    // Canvas2DRecorderContext.
    "save", "restore", "reset", "scale", "rotate", "translate", "transform", "getTransform",
    "setTransform", "resetTransform", "globalAlpha", "globalCompositeOperation", "filter",
    "imageSmoothingEnabled", "imageSmoothingQuality", "strokeStyle", "fillStyle",
    "createLinearGradient", "createRadialGradient", "createPattern", "createConicGradient",
    "shadowOffsetX", "shadowOffsetY", "shadowBlur", "shadowColor", "clearRect", "fillRect",
    "strokeRect", "beginPath", "fill", "stroke", "clip", "isPointInPath", "isPointInStroke",
    "drawImage", "lineWidth", "lineCap", "lineJoin", "miterLimit", "setLineDash", "getLineDash",
    "lineDashOffset",
    // CanvasPath.
    "closePath", "moveTo", "lineTo", "quadraticCurveTo", "bezierCurveTo", "arcTo", "rect",
    "roundRect", "arc", "ellipse",
];
