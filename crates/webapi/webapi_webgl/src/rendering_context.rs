//! WebGLRenderingContext / WebGL2RenderingContext script members (Blink
//! modules/webgl/webgl_rendering_context_base.cc and its generated V8
//! bindings): argument conversion over the `webgl` engine's
//! `WebGLRenderingContextState`, with typed-array arguments read through
//! `webapi_bindings::typed_array`. Moved from the WebGL arm of
//! crates/webapi/webapi/src/dom_bindings.rs `DOMJavaScriptBindings::call`.

use javascript::javascript_runtime::{HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::{self, type_error, unhandled};
use webapi_bindings::typed_array::{webgl_f32_values, webgl_i32_values, webgl_u32_values};

/// One host call on a WebGL context. `notify_dirty` runs right after a
/// draw call (clear, drawArrays, drawElements) changes the drawing buffer;
/// the facade forwards it to the Page's canvas dirty handler
/// (Blink WebGLRenderingContextBase::MarkContextChanged).
pub fn CallWebGLContext(
    context: &webgl::WebGLRenderingContextState,
    member: &str,
    arguments: &[HostValue],
    notify_dirty: &mut dyn FnMut(),
) -> HostResult {
    let number = |index: usize| match arguments.get(index) {
        Some(HostValue::Number(value)) => Some(*value),
        _ => None,
    };
    let object = |index: usize| number(index).map(|value| value as u32);
    match member {
        "createShader" => object(0)
            .and_then(|kind| context.CreateShader(kind))
            .map_or_else(
                || host_result::value(HostValue::Null(JavaScriptNull)),
                |id| host_result::value(HostValue::Number(f64::from(id))),
            ),
        "shaderSource" => match (object(0), arguments.get(1)) {
            (Some(shader), Some(HostValue::String(source))) => {
                context.ShaderSource(shader, source.clone());
                HostResult::default()
            }
            _ => type_error("shaderSource requires shader and source"),
        },
        "compileShader" => match object(0) {
            Some(shader) => {
                context.CompileShader(shader);
                HostResult::default()
            }
            None => type_error("compileShader requires shader"),
        },
        "getShaderParameter" => match (object(0), object(1)) {
            (Some(shader), Some(parameter)) => host_result::value(HostValue::Boolean(
                context.ShaderParameter(shader, parameter),
            )),
            _ => type_error("getShaderParameter requires shader and pname"),
        },
        "getShaderInfoLog" => match object(0) {
            Some(shader) => host_result::value(HostValue::String(context.ShaderInfoLog(shader))),
            None => type_error("getShaderInfoLog requires shader"),
        },
        "createProgram" => {
            host_result::value(HostValue::Number(f64::from(context.CreateProgram())))
        }
        "attachShader" => match (object(0), object(1)) {
            (Some(program), Some(shader)) => {
                context.AttachShader(program, shader);
                HostResult::default()
            }
            _ => type_error("attachShader requires program and shader"),
        },
        "linkProgram" => match object(0) {
            Some(program) => {
                context.LinkProgram(program);
                HostResult::default()
            }
            None => type_error("linkProgram requires program"),
        },
        "getProgramParameter" => match (object(0), object(1)) {
            (Some(program), Some(parameter))
                if matches!(
                    parameter,
                    webgl::ACTIVE_UNIFORMS | webgl::ACTIVE_ATTRIBUTES
                ) =>
            {
                host_result::value(HostValue::Number(f64::from(
                    context.ProgramParameterInteger(program, parameter),
                )))
            }
            (Some(program), Some(parameter)) => host_result::value(HostValue::Boolean(
                context.ProgramParameter(program, parameter),
            )),
            _ => type_error("getProgramParameter requires program and pname"),
        },
        "getProgramInfoLog" => match object(0) {
            Some(program) => {
                host_result::value(HostValue::String(context.ProgramInfoLog(program)))
            }
            None => type_error("getProgramInfoLog requires program"),
        },
        "deleteShader" => match object(0) {
            Some(shader) => {
                context.DeleteShader(shader);
                HostResult::default()
            }
            None => type_error("deleteShader requires shader"),
        },
        "getActiveUniform" | "getActiveAttrib" => match (object(0), object(1)) {
            (Some(program), Some(index)) => {
                let info = if member == "getActiveUniform" {
                    context.ActiveUniform(program, index)
                } else {
                    context.ActiveAttrib(program, index)
                };
                info.map_or_else(
                    || host_result::value(HostValue::Null(JavaScriptNull)),
                    |info| {
                        host_result::value(HostValue::Record(vec![
                            ("name".into(), HostValue::String(info.name)),
                            ("size".into(), HostValue::Number(f64::from(info.size))),
                            ("type".into(), HostValue::Number(f64::from(info.kind))),
                        ]))
                    },
                )
            }
            _ => type_error("active-info query requires program and index"),
        },
        "getUniformLocation" => match (object(0), arguments.get(1)) {
            (Some(program), Some(HostValue::String(name))) => {
                context.GetUniformLocation(program, name).map_or_else(
                    || host_result::value(HostValue::Null(JavaScriptNull)),
                    |location| host_result::value(HostValue::Number(f64::from(location))),
                )
            }
            _ => type_error("getUniformLocation requires program and name"),
        },
        "useProgram" => match object(0) {
            Some(program) => {
                context.UseProgram(program);
                HostResult::default()
            }
            None => type_error("useProgram requires program"),
        },
        "getAttribLocation" => match (object(0), arguments.get(1)) {
            (Some(program), Some(HostValue::String(name))) => host_result::value(
                HostValue::Number(f64::from(context.GetAttribLocation(program, name))),
            ),
            _ => type_error("getAttribLocation requires program and name"),
        },
        "createBuffer" => host_result::value(HostValue::Number(f64::from(context.CreateBuffer()))),
        "bindBuffer" => match (object(0), arguments.get(1)) {
            (Some(target), Some(HostValue::Number(buffer))) => {
                context.BindBuffer(target, Some(*buffer as u32));
                HostResult::default()
            }
            (Some(target), Some(HostValue::Null(_))) => {
                context.BindBuffer(target, None);
                HostResult::default()
            }
            _ => type_error("bindBuffer requires target and buffer"),
        },
        "bufferData" => match (object(0), arguments.get(1), object(2)) {
            (Some(target), Some(HostValue::Bytes(bytes)), Some(usage)) => {
                context.BufferData(target, bytes, usage);
                HostResult::default()
            }
            _ => type_error("bufferData requires target, bytes and usage"),
        },
        "createTexture" => {
            host_result::value(HostValue::Number(f64::from(context.CreateTexture())))
        }
        "bindTexture" => match (object(0), arguments.get(1)) {
            (Some(target), Some(HostValue::Number(texture))) => {
                context.BindTexture(target, Some(*texture as u32));
                HostResult::default()
            }
            (Some(target), Some(HostValue::Null(_))) => {
                context.BindTexture(target, None);
                HostResult::default()
            }
            _ => type_error("bindTexture requires target and texture"),
        },
        "texParameteri" => match (object(0), object(1), number(2)) {
            (Some(target), Some(name), Some(value)) => {
                context.TexParameteri(target, name, value as i32);
                HostResult::default()
            }
            _ => type_error("texParameteri requires target, pname and value"),
        },
        "texImage2D" => match (
            object(0),
            number(1),
            number(2),
            number(3),
            number(4),
            number(5),
            object(6),
            object(7),
            arguments.get(8),
        ) {
            (
                Some(target),
                Some(level),
                Some(internal_format),
                Some(width),
                Some(height),
                Some(border),
                Some(format),
                Some(kind),
                Some(pixels),
            ) => {
                let pixels = match pixels {
                    HostValue::Bytes(bytes) => Some(bytes.as_ref()),
                    HostValue::Null(_) => None,
                    _ => {
                        return type_error("texImage2D pixels must be bytes or null");
                    }
                };
                context.TexImage2D(
                    target,
                    level as i32,
                    internal_format as i32,
                    width as i32,
                    height as i32,
                    border as i32,
                    format,
                    kind,
                    pixels,
                );
                HostResult::default()
            }
            _ => type_error("texImage2D requires nine arguments"),
        },
        "enableVertexAttribArray" => match object(0) {
            Some(index) => {
                context.EnableVertexAttribArray(index);
                HostResult::default()
            }
            None => type_error("enableVertexAttribArray requires index"),
        },
        "vertexAttrib2fv" => match (object(0), number(1), number(2)) {
            (Some(index), Some(x), Some(y)) => {
                context.VertexAttrib2fv(index, &[x as f32, y as f32]);
                HostResult::default()
            }
            _ => type_error("vertexAttrib2fv requires index and two values"),
        },
        "createVertexArray" => {
            host_result::value(HostValue::Number(f64::from(context.CreateVertexArray())))
        }
        "bindVertexArray" => match arguments.first() {
            Some(HostValue::Number(vertex_array)) => {
                context.BindVertexArray(Some(*vertex_array as u32));
                HostResult::default()
            }
            Some(HostValue::Null(_)) => {
                context.BindVertexArray(None);
                HostResult::default()
            }
            _ => type_error("bindVertexArray requires a vertex array or null"),
        },
        "vertexAttribPointer" => match (
            object(0),
            number(1),
            object(2),
            arguments.get(3),
            number(4),
            number(5),
        ) {
            (
                Some(index),
                Some(size),
                Some(kind),
                Some(HostValue::Boolean(normalized)),
                Some(stride),
                Some(offset),
            ) => {
                context.VertexAttribPointer(
                    index,
                    size as i32,
                    kind,
                    *normalized,
                    stride as i32,
                    offset as usize,
                );
                HostResult::default()
            }
            _ => type_error("vertexAttribPointer requires six arguments"),
        },
        "viewport" => match (number(0), number(1), number(2), number(3)) {
            (Some(x), Some(y), Some(width), Some(height)) => {
                context.Viewport(x as i32, y as i32, width as i32, height as i32);
                HostResult::default()
            }
            _ => type_error("viewport requires four numbers"),
        },
        "clearColor" => match (number(0), number(1), number(2), number(3)) {
            (Some(r), Some(g), Some(b), Some(a)) => {
                context.ClearColor(r as f32, g as f32, b as f32, a as f32);
                HostResult::default()
            }
            _ => type_error("clearColor requires four numbers"),
        },
        "clearDepth" => match number(0) {
            Some(depth) => {
                context.ClearDepth(depth);
                HostResult::default()
            }
            None => type_error("clearDepth requires a number"),
        },
        "clearStencil" => match number(0) {
            Some(stencil) => {
                context.ClearStencil(stencil as i32);
                HostResult::default()
            }
            None => type_error("clearStencil requires a number"),
        },
        "enable" | "disable" | "depthFunc" | "frontFace" | "cullFace" => match object(0) {
            Some(value) => {
                match member {
                    "enable" => context.Enable(value),
                    "disable" => context.Disable(value),
                    "depthFunc" => context.DepthFunc(value),
                    "frontFace" => context.FrontFace(value),
                    "cullFace" => context.CullFace(value),
                    _ => unreachable!(),
                }
                HostResult::default()
            }
            None => type_error("WebGL state call requires an enum"),
        },
        "scissor" => match (number(0), number(1), number(2), number(3)) {
            (Some(x), Some(y), Some(width), Some(height)) => {
                context.Scissor(x as i32, y as i32, width as i32, height as i32);
                HostResult::default()
            }
            _ => type_error("scissor requires four numbers"),
        },
        "depthMask" => match arguments.first() {
            Some(HostValue::Boolean(enabled)) => {
                context.DepthMask(*enabled);
                HostResult::default()
            }
            _ => type_error("depthMask requires a boolean"),
        },
        "colorMask" => match arguments {
            [HostValue::Boolean(red), HostValue::Boolean(green), HostValue::Boolean(blue), HostValue::Boolean(alpha), ..] =>
            {
                context.ColorMask(*red, *green, *blue, *alpha);
                HostResult::default()
            }
            _ => type_error("colorMask requires four booleans"),
        },
        "blendEquation" => match object(0) {
            Some(mode) => {
                context.BlendEquation(mode);
                HostResult::default()
            }
            None => type_error("blendEquation requires a mode"),
        },
        "blendFuncSeparate" => match (object(0), object(1), object(2), object(3)) {
            (
                Some(source_rgb),
                Some(destination_rgb),
                Some(source_alpha),
                Some(destination_alpha),
            ) => {
                context.BlendFuncSeparate(
                    source_rgb,
                    destination_rgb,
                    source_alpha,
                    destination_alpha,
                );
                HostResult::default()
            }
            _ => type_error("blendFuncSeparate requires four enums"),
        },
        "bindFramebuffer" => match (object(0), arguments.get(1)) {
            (Some(_), Some(HostValue::Null(_))) => {
                context.BindDefaultFramebuffer();
                HostResult::default()
            }
            _ => type_error("only the default framebuffer is supported"),
        },
        "drawBuffers" => match object(0) {
            Some(_) => {
                context.DrawDefaultBuffer();
                HostResult::default()
            }
            None => type_error("drawBuffers requires a buffer enum"),
        },
        "clear" => match object(0) {
            Some(mask) => {
                context.Clear(mask);
                notify_dirty();
                HostResult::default()
            }
            None => type_error("clear requires mask"),
        },
        "drawArrays" => match (object(0), number(1), number(2)) {
            (Some(mode), Some(first), Some(count)) => {
                context.DrawArrays(mode, first as i32, count as i32);
                notify_dirty();
                HostResult::default()
            }
            _ => type_error("drawArrays requires mode, first and count"),
        },
        "drawElements" => match (object(0), number(1), object(2), number(3)) {
            (Some(mode), Some(count), Some(kind), Some(offset)) => {
                context.DrawElements(mode, count as i32, kind, offset as usize);
                notify_dirty();
                HostResult::default()
            }
            _ => type_error("drawElements requires mode, count, type and offset"),
        },
        "uniformMatrix2fv" | "uniformMatrix3fv" | "uniformMatrix4fv" => {
            match (object(0), arguments.get(1), arguments.get(2)) {
                (
                    Some(location),
                    Some(HostValue::Boolean(transpose)),
                    Some(HostValue::Bytes(bytes)),
                ) => match webgl_f32_values(bytes) {
                    Some(values) => {
                        match member {
                            "uniformMatrix2fv" => {
                                context.UniformMatrix2fv(location, *transpose, &values)
                            }
                            "uniformMatrix3fv" => {
                                context.UniformMatrix3fv(location, *transpose, &values)
                            }
                            "uniformMatrix4fv" => {
                                context.UniformMatrix4fv(location, *transpose, &values)
                            }
                            _ => unreachable!(),
                        }
                        HostResult::default()
                    }
                    None => type_error("uniform matrix data is not Float32-aligned"),
                },
                _ => type_error(
                    "uniform matrix call requires location, transpose and values",
                ),
            }
        }
        "uniform1fv" | "uniform2fv" | "uniform3fv" | "uniform4fv" => {
            match (object(0), arguments.get(1)) {
                (Some(location), Some(HostValue::Bytes(bytes))) => {
                    match webgl_f32_values(bytes) {
                        Some(values) => {
                            match member {
                                "uniform1fv" => context.Uniform1fv(location, &values),
                                "uniform2fv" => context.Uniform2fv(location, &values),
                                "uniform3fv" => context.Uniform3fv(location, &values),
                                "uniform4fv" => context.Uniform4fv(location, &values),
                                _ => unreachable!(),
                            }
                            HostResult::default()
                        }
                        None => type_error("uniform data is not Float32-aligned"),
                    }
                }
                _ => type_error("uniform vector call requires location and values"),
            }
        }
        "uniform2f" => match (object(0), number(1), number(2)) {
            (Some(location), Some(x), Some(y)) => {
                context.Uniform2f(location, x as f32, y as f32);
                HostResult::default()
            }
            _ => type_error("uniform2f requires location and two values"),
        },
        "uniform3f" => match (object(0), number(1), number(2), number(3)) {
            (Some(location), Some(x), Some(y), Some(z)) => {
                context.Uniform3f(location, x as f32, y as f32, z as f32);
                HostResult::default()
            }
            _ => type_error("uniform3f requires location and three values"),
        },
        "uniform4f" => match (object(0), number(1), number(2), number(3), number(4)) {
            (Some(location), Some(x), Some(y), Some(z), Some(w)) => {
                context.Uniform4f(location, x as f32, y as f32, z as f32, w as f32);
                HostResult::default()
            }
            _ => type_error("uniform4f requires location and four values"),
        },
        "uniform1f" => match (object(0), number(1)) {
            (Some(location), Some(value)) => {
                context.Uniform1f(location, value as f32);
                HostResult::default()
            }
            _ => type_error("uniform1f requires location and value"),
        },
        "uniform1i" => match (object(0), number(1)) {
            (Some(location), Some(value)) => {
                context.Uniform1i(location, value as i32);
                HostResult::default()
            }
            _ => type_error("uniform1i requires location and value"),
        },
        "uniform2i" => match (object(0), number(1), number(2)) {
            (Some(location), Some(x), Some(y)) => {
                context.Uniform2i(location, x as i32, y as i32);
                HostResult::default()
            }
            _ => type_error("uniform2i requires location and two values"),
        },
        "uniform3i" => match (object(0), number(1), number(2), number(3)) {
            (Some(location), Some(x), Some(y), Some(z)) => {
                context.Uniform3i(location, x as i32, y as i32, z as i32);
                HostResult::default()
            }
            _ => type_error("uniform3i requires location and three values"),
        },
        "uniform4i" => match (object(0), number(1), number(2), number(3), number(4)) {
            (Some(location), Some(x), Some(y), Some(z), Some(w)) => {
                context.Uniform4i(location, x as i32, y as i32, z as i32, w as i32);
                HostResult::default()
            }
            _ => type_error("uniform4i requires location and four values"),
        },
        "uniform1iv" | "uniform2iv" | "uniform3iv" | "uniform4iv" => {
            match (object(0), arguments.get(1)) {
                (Some(location), Some(HostValue::Bytes(bytes))) => {
                    match webgl_i32_values(bytes) {
                        Some(values) => {
                            match member {
                                "uniform1iv" => context.Uniform1iv(location, &values),
                                "uniform2iv" => context.Uniform2iv(location, &values),
                                "uniform3iv" => context.Uniform3iv(location, &values),
                                "uniform4iv" => context.Uniform4iv(location, &values),
                                _ => unreachable!(),
                            }
                            HostResult::default()
                        }
                        None => type_error("uniform data is not Int32-aligned"),
                    }
                }
                _ => type_error("uniform vector call requires location and values"),
            }
        }
        "uniform1ui" => match (object(0), object(1)) {
            (Some(location), Some(value)) => {
                context.Uniform1ui(location, value);
                HostResult::default()
            }
            _ => type_error("uniform1ui requires location and value"),
        },
        "uniform2ui" => match (object(0), object(1), object(2)) {
            (Some(location), Some(x), Some(y)) => {
                context.Uniform2ui(location, x, y);
                HostResult::default()
            }
            _ => type_error("uniform2ui requires location and two values"),
        },
        "uniform3ui" => match (object(0), object(1), object(2), object(3)) {
            (Some(location), Some(x), Some(y), Some(z)) => {
                context.Uniform3ui(location, x, y, z);
                HostResult::default()
            }
            _ => type_error("uniform3ui requires location and three values"),
        },
        "uniform4ui" => match (object(0), object(1), object(2), object(3), object(4)) {
            (Some(location), Some(x), Some(y), Some(z), Some(w)) => {
                context.Uniform4ui(location, x, y, z, w);
                HostResult::default()
            }
            _ => type_error("uniform4ui requires location and four values"),
        },
        "uniform1uiv" | "uniform2uiv" | "uniform3uiv" | "uniform4uiv" => {
            match (object(0), arguments.get(1)) {
                (Some(location), Some(HostValue::Bytes(bytes))) => {
                    match webgl_u32_values(bytes) {
                        Some(values) => {
                            match member {
                                "uniform1uiv" => context.Uniform1uiv(location, &values),
                                "uniform2uiv" => context.Uniform2uiv(location, &values),
                                "uniform3uiv" => context.Uniform3uiv(location, &values),
                                "uniform4uiv" => context.Uniform4uiv(location, &values),
                                _ => unreachable!(),
                            }
                            HostResult::default()
                        }
                        None => type_error("uniform data is not Uint32-aligned"),
                    }
                }
                _ => type_error("uniform vector call requires location and values"),
            }
        }
        "getShaderPrecisionFormat" => host_result::value(HostValue::Record(vec![
            ("rangeMin".into(), HostValue::Number(127.0)),
            ("rangeMax".into(), HostValue::Number(127.0)),
            ("precision".into(), HostValue::Number(23.0)),
        ])),
        "getParameter" => match object(0) {
            Some(webgl::VENDOR) => host_result::value(HostValue::String("WebKit".into())),
            Some(webgl::RENDERER) => host_result::value(HostValue::String("WebKit WebGL".into())),
            Some(webgl::VERSION) => host_result::value(HostValue::String(
                if context.ContextType() == canvas::CanvasContextType::WebGL2 {
                    "WebGL 2.0 (OpenGL ES 3.0 Chromium)"
                } else {
                    "WebGL 1.0 (OpenGL ES 2.0 Chromium)"
                }
                .into(),
            )),
            Some(webgl::SHADING_LANGUAGE_VERSION) => host_result::value(HostValue::String(
                if context.ContextType() == canvas::CanvasContextType::WebGL2 {
                    "WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0 Chromium)"
                } else {
                    "WebGL GLSL ES 1.0 (OpenGL ES GLSL ES 1.0 Chromium)"
                }
                .into(),
            )),
            Some(parameter @ (webgl::VIEWPORT | webgl::SCISSOR_BOX)) => {
                let bytes = context
                    .IntegerParameters(parameter, 4)
                    .into_iter()
                    .flat_map(i32::to_ne_bytes)
                    .collect::<Vec<_>>();
                host_result::value(HostValue::Bytes(bytes.into()))
            }
            Some(
                parameter @ (webgl::ALIASED_POINT_SIZE_RANGE
                | webgl::ALIASED_LINE_WIDTH_RANGE),
            ) => {
                let bytes = context
                    .FloatParameters(parameter, 2)
                    .into_iter()
                    .flat_map(f32::to_ne_bytes)
                    .collect::<Vec<_>>();
                host_result::value(HostValue::Bytes(bytes.into()))
            }
            Some(parameter) => host_result::value(HostValue::Number(f64::from(
                context.IntegerParameter(parameter),
            ))),
            None => type_error("getParameter requires pname"),
        },
        "getExtension" => host_result::value(HostValue::Null(JavaScriptNull)),
        "getContextAttributes" => host_result::value(HostValue::Record(vec![
            ("alpha".into(), HostValue::Boolean(true)),
            ("depth".into(), HostValue::Boolean(true)),
            ("stencil".into(), HostValue::Boolean(true)),
            ("antialias".into(), HostValue::Boolean(true)),
            ("premultipliedAlpha".into(), HostValue::Boolean(true)),
            ("preserveDrawingBuffer".into(), HostValue::Boolean(false)),
            // canvas_context_creation_attributes_core.h:34-39 keeps
            // the requested value even if backend admission disables
            // the effective low-latency mode used by input routing.
            (
                "desynchronized".into(),
                HostValue::Boolean(context.CreationAttributes().desynchronized_specified),
            ),
            (
                "failIfMajorPerformanceCaveat".into(),
                HostValue::Boolean(false),
            ),
            (
                "powerPreference".into(),
                HostValue::String("default".into()),
            ),
        ])),
        "getError" => host_result::value(HostValue::Number(f64::from(context.GetError()))),
        "__snapshot" => context.Snapshot().map_or_else(
            || host_result::value(HostValue::Null(JavaScriptNull)),
            |snapshot| host_result::value(HostValue::Bytes(snapshot.pixels.into())),
        ),
        _ => unhandled(),
    }
}
