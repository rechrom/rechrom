// Generate the WebIDL bindings of idl/*.idl (copied from Chromium
// third_party/blink/renderer/modules/webgl at the pinned revision
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15; each file's header names its
// webidl_codegen adaptations) into $OUT_DIR/webidl.rs and the bootstrap
// installation of the bound interfaces into $OUT_DIR/webidl.js.
//
// `native` members are the WebGLRenderingContextBase /
// WebGL2RenderingContextBase members `rendering_context` implemented on the
// hand-written glue, now behind `bindings::WebGLContextBinding`. `host`
// members are installed and converted by the generated bootstrap but still
// answered by the facade through `bindings::CallHostMember`:
// getActiveUniform / getActiveAttrib / getShaderPrecisionFormat return
// WebGLActiveInfo / WebGLShaderPrecisionFormat, interfaces Rechrom does not
// expose (they stay plain records, as before); getParameter (its VIEWPORT /
// SCISSOR_BOX / ALIASED_*_RANGE results are new Int32Array / Float32Array
// objects the runtime creates) and readPixels (its [ViewReference] view is
// filled in place) are prepared by `bindings::PrepareContextMember` and run
// with the realm runtime. Members in neither list are not exposed yet.
//
// WebGLBuffer, WebGLProgram, WebGLShader, WebGLTexture, WebGLUniformLocation
// and WebGLVertexArrayObject are bound for their interface objects only (the
// hand-written binding exposed the same six). Their parent WebGLObject is not
// copied: it has no interface object in Rechrom yet, so the bootstrap keeps a
// hand-written, non-global WebGLObject class for them to extend.
//
// The interfaces are installed regardless of the `webgl_vertical_slice`
// feature, as the hand-written ones were; the feature still gates context
// creation (`context_table::WEBGL_CONTEXTS_EXPOSED`).
use webidl_codegen::Binding;

const BASE_NATIVE: &[&str] = &[
    "createShader",
    "shaderSource",
    "compileShader",
    "getShaderParameter",
    "getShaderInfoLog",
    "deleteShader",
    "createProgram",
    "attachShader",
    "linkProgram",
    "getProgramParameter",
    "getProgramInfoLog",
    "useProgram",
    "getAttribLocation",
    "getUniformLocation",
    "createBuffer",
    "bindBuffer",
    "bufferData",
    "createTexture",
    "bindTexture",
    "texParameteri",
    "texImage2D",
    "enableVertexAttribArray",
    "vertexAttrib2fv",
    "vertexAttribPointer",
    "viewport",
    "scissor",
    "clearColor",
    "clearDepth",
    "clearStencil",
    "enable",
    "disable",
    "depthFunc",
    "depthMask",
    "colorMask",
    "frontFace",
    "cullFace",
    "blendEquation",
    "blendFuncSeparate",
    "bindFramebuffer",
    "clear",
    "drawArrays",
    "drawElements",
    "uniform1f",
    "uniform2f",
    "uniform3f",
    "uniform4f",
    "uniform1i",
    "uniform2i",
    "uniform3i",
    "uniform4i",
    "uniform1fv",
    "uniform2fv",
    "uniform3fv",
    "uniform4fv",
    "uniform1iv",
    "uniform2iv",
    "uniform3iv",
    "uniform4iv",
    "uniformMatrix2fv",
    "uniformMatrix3fv",
    "uniformMatrix4fv",
    "getExtension",
    "getContextAttributes",
    "getError",
];

const WEBGL2_NATIVE: &[&str] = &[
    "uniform1ui",
    "uniform2ui",
    "uniform3ui",
    "uniform4ui",
    "uniform1uiv",
    "uniform2uiv",
    "uniform3uiv",
    "uniform4uiv",
    "createVertexArray",
    "bindVertexArray",
    "drawBuffers",
];

const BASE_HOST: &[&str] = &[
    "getActiveUniform",
    "getActiveAttrib",
    "getShaderPrecisionFormat",
    "getParameter",
    "readPixels",
];

fn main() {
    let webgl2: Vec<&'static str> = BASE_NATIVE.iter().chain(WEBGL2_NATIVE).copied().collect();
    let object = |interface| Binding {
        interface,
        native: &[],
        host: &[],
    };
    webidl_codegen::GenerateBindings(&[
        Binding {
            interface: "WebGLRenderingContext",
            native: BASE_NATIVE,
            host: BASE_HOST,
        },
        Binding {
            interface: "WebGL2RenderingContext",
            native: webgl2.leak(),
            host: BASE_HOST,
        },
        // WebGLObject (webgl_object.idl): the object interfaces' parent,
        // an interface object without members.
        object("WebGLObject"),
        object("WebGLBuffer"),
        object("WebGLProgram"),
        object("WebGLShader"),
        object("WebGLTexture"),
        object("WebGLUniformLocation"),
        object("WebGLVertexArrayObject"),
    ]);
}
