//! The generated WebGL interfaces of this area (`idl`): their registration
//! entries, the wrapper brand checks (Blink's WrapperTypeInfo check of the
//! generated callbacks) and the native implementation of the context
//! members (Blink modules/webgl/webgl_rendering_context_base.cc and
//! webgl2_rendering_context_base.cc over the `webgl` engine).
//!
//! [`WebGLContextBinding`] implements both generated context traits:
//! `WebGLRenderingContextImpl` (WebGLRenderingContext includes
//! WebGLRenderingContextBase) and `WebGL2RenderingContextImpl`
//! (WebGL2RenderingContext includes WebGLRenderingContextBase and
//! WebGL2RenderingContextBase). The shared WebGLRenderingContextBase members
//! are written once (`webgl_base_members!`) and expanded into both impls,
//! as Blink's two context classes share WebGLRenderingContextBase.
//!
//! WebGL objects cross as wrappers (Blink WebGLObject ScriptWrappables):
//! create* and getUniformLocation return a new wrapper from the realm's
//! `WebGLContexts` table ([`WebGLContexts::WrapObject`]), and an object
//! argument, whose interface the generated bootstrap has brand-checked
//! through [`Implements`], resolves to the engine name it wraps.
//!
//! Members the hand-written glue answers with values the generated wire
//! cannot carry are `host` members (build.rs) or hand-written script; the
//! facade answers both through [`CallHostMember`].
//!
//! Not translated yet (the engine has no error door for them): Blink's
//! WebGLRenderingContextBase::ValidateWebGLObject (an object of another
//! context synthesizes INVALID_OPERATION), the lost-context early returns
//! and the uniform location / current program check. As before, an object
//! argument names its engine object whatever context created it.

use javascript::javascript_runtime::{HostObjectId, HostObjectRef, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::unhandled;
use webapi_bindings::idl::{DOMString, IDLBufferSource, IDLException, IDLOperation, IDLResult};

use crate::context_table::{WebGLContexts, WebGLObjectKind};
use crate::idl::{
    WebGL2RenderingContextImpl, WebGLContextAttributes, WebGLPowerPreference,
    WebGLRenderingContextImpl,
};

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// The native side of the generated WebGL context interfaces for one
/// context wrapper.
pub struct WebGLContextBinding<'a> {
    contexts: &'a WebGLContexts,
    context_id: HostObjectId,
    context: webgl::WebGLRenderingContextState,
    /// Runs right after a draw call (clear, drawArrays, drawElements)
    /// changes the drawing buffer; the facade forwards it to the Page's
    /// canvas dirty handler (Blink WebGLRenderingContextBase::
    /// MarkContextChanged).
    notify_dirty: &'a mut dyn FnMut(),
}

impl<'a> WebGLContextBinding<'a> {
    /// The binding of context wrapper `context_id`; `None` when `id` is no
    /// context of `contexts`.
    pub fn new(
        contexts: &'a WebGLContexts,
        context_id: HostObjectId,
        notify_dirty: &'a mut dyn FnMut(),
    ) -> Option<Self> {
        Some(Self {
            context: contexts.Context(context_id)?,
            contexts,
            context_id,
            notify_dirty,
        })
    }

    /// A new wrapper for engine object `name`.
    fn Wrap(&self, kind: WebGLObjectKind, name: u32) -> HostObjectRef {
        self.contexts.WrapObject(self.context_id, kind, name)
    }

    /// The engine name of WebGL object wrapper `object` of `kind`. The
    /// generated bootstrap has checked the interface; a wrapper this table
    /// does not know is the binding layer's TypeError.
    fn Name(&self, object: HostObjectRef, kind: WebGLObjectKind) -> IDLResult<u32> {
        match self.contexts.Object(object.id) {
            Some(record) if record.kind == kind => Ok(record.name),
            _ => Err(IDLException::TypeError(format!(
                "The provided value is not of type '{}'.",
                kind.InterfaceName()
            ))),
        }
    }

    fn OptionalName(
        &self,
        object: Option<HostObjectRef>,
        kind: WebGLObjectKind,
    ) -> IDLResult<Option<u32>> {
        object.map(|object| self.Name(object, kind)).transpose()
    }

    /// A uniform location argument; `None` for null (Blink's uniform*
    /// return early for a null location without an error).
    fn Location(&self, location: Option<HostObjectRef>) -> IDLResult<Option<u32>> {
        self.OptionalName(location, WebGLObjectKind::UniformLocation)
    }

    fn MarkContextChanged(&mut self) {
        (self.notify_dirty)();
    }
}

/// WebGL2RenderingContextBase's (srcOffset, srcLength) sub-range of a
/// uniform array (webgl2_rendering_context_base.cc
/// ValidateUniformMatrixParameters / ValidateUniformParameters): `None`
/// where Blink synthesizes INVALID_VALUE and returns.
fn SubSpan<T>(values: &[T], src_offset: u32, src_length: u32) -> Option<&[T]> {
    let offset = usize::try_from(src_offset).ok()?;
    let rest = values.get(offset..)?;
    if src_length == 0 {
        Some(rest)
    } else {
        rest.get(..usize::try_from(src_length).ok()?)
    }
}

/// A GLintptr byte offset as the engine's usize (the hand-written glue's
/// saturating `f64 as usize`: a negative offset is 0).
fn ByteOffset(offset: i64) -> usize {
    usize::try_from(offset).unwrap_or(0)
}

/// The WebGLRenderingContextBase members `rendering_context` implemented,
/// shared by both context traits.
macro_rules! webgl_base_members {
    () => {
        // Shaders and programs.

        fn createShader(&mut self, kind: u32) -> IDLResult<Option<HostObjectRef>> {
            Ok(self
                .context
                .CreateShader(kind)
                .map(|shader| self.Wrap(WebGLObjectKind::Shader, shader)))
        }

        fn shaderSource(&mut self, shader: HostObjectRef, source: DOMString) -> IDLResult<()> {
            let shader = self.Name(shader, WebGLObjectKind::Shader)?;
            self.context.ShaderSource(shader, source.ToText());
            Ok(())
        }

        fn compileShader(&mut self, shader: HostObjectRef) -> IDLResult<()> {
            let shader = self.Name(shader, WebGLObjectKind::Shader)?;
            self.context.CompileShader(shader);
            Ok(())
        }

        fn getShaderParameter(&mut self, shader: HostObjectRef, pname: u32) -> IDLResult<HostValue> {
            let shader = self.Name(shader, WebGLObjectKind::Shader)?;
            Ok(HostValue::Boolean(self.context.ShaderParameter(shader, pname)))
        }

        fn getShaderInfoLog(&mut self, shader: HostObjectRef) -> IDLResult<Option<DOMString>> {
            let shader = self.Name(shader, WebGLObjectKind::Shader)?;
            Ok(Some(DOMString::Text(self.context.ShaderInfoLog(shader))))
        }

        fn deleteShader(&mut self, shader: Option<HostObjectRef>) -> IDLResult<()> {
            if let Some(shader) = self.OptionalName(shader, WebGLObjectKind::Shader)? {
                self.context.DeleteShader(shader);
            }
            Ok(())
        }

        fn createProgram(&mut self) -> IDLResult<HostObjectRef> {
            let program = self.context.CreateProgram();
            Ok(self.Wrap(WebGLObjectKind::Program, program))
        }

        fn attachShader(&mut self, program: HostObjectRef, shader: HostObjectRef) -> IDLResult<()> {
            let program = self.Name(program, WebGLObjectKind::Program)?;
            let shader = self.Name(shader, WebGLObjectKind::Shader)?;
            self.context.AttachShader(program, shader);
            Ok(())
        }

        fn linkProgram(&mut self, program: HostObjectRef) -> IDLResult<()> {
            let program = self.Name(program, WebGLObjectKind::Program)?;
            self.context.LinkProgram(program);
            Ok(())
        }

        fn getProgramParameter(&mut self, program: HostObjectRef, pname: u32) -> IDLResult<HostValue> {
            let program = self.Name(program, WebGLObjectKind::Program)?;
            Ok(if matches!(pname, webgl::ACTIVE_UNIFORMS | webgl::ACTIVE_ATTRIBUTES) {
                HostValue::Number(f64::from(self.context.ProgramParameterInteger(program, pname)))
            } else {
                HostValue::Boolean(self.context.ProgramParameter(program, pname))
            })
        }

        fn getProgramInfoLog(&mut self, program: HostObjectRef) -> IDLResult<Option<DOMString>> {
            let program = self.Name(program, WebGLObjectKind::Program)?;
            Ok(Some(DOMString::Text(self.context.ProgramInfoLog(program))))
        }

        fn useProgram(&mut self, program: Option<HostObjectRef>) -> IDLResult<()> {
            // Unbinding the program (useProgram(null)) has no engine
            // operation yet; the hand-written glue rejected it the same way.
            let Some(program) = self.OptionalName(program, WebGLObjectKind::Program)? else {
                return Err(IDLException::TypeError(
                    "useProgram(null) is not supported yet".into(),
                ));
            };
            self.context.UseProgram(program);
            Ok(())
        }

        fn getAttribLocation(&mut self, program: HostObjectRef, name: DOMString) -> IDLResult<i32> {
            let program = self.Name(program, WebGLObjectKind::Program)?;
            Ok(self.context.GetAttribLocation(program, &name.ToText()))
        }

        fn getUniformLocation(
            &mut self,
            program: HostObjectRef,
            name: DOMString,
        ) -> IDLResult<Option<HostObjectRef>> {
            let program = self.Name(program, WebGLObjectKind::Program)?;
            Ok(self
                .context
                .GetUniformLocation(program, &name.ToText())
                .map(|location| self.Wrap(WebGLObjectKind::UniformLocation, location)))
        }

        // Buffers.

        fn createBuffer(&mut self) -> IDLResult<HostObjectRef> {
            let buffer = self.context.CreateBuffer();
            Ok(self.Wrap(WebGLObjectKind::Buffer, buffer))
        }

        fn bindBuffer(&mut self, target: u32, buffer: Option<HostObjectRef>) -> IDLResult<()> {
            let buffer = self.OptionalName(buffer, WebGLObjectKind::Buffer)?;
            self.context.BindBuffer(target, buffer);
            Ok(())
        }

        /// bufferData(target, size, usage): the engine has no
        /// zero-initialized allocation yet; the hand-written glue rejected
        /// a size the same way.
        fn bufferData(&mut self, target: u32, size: i64, usage: u32) -> IDLResult<()> {
            let _ = (target, size, usage);
            Err(IDLException::TypeError(
                "bufferData(target, size, usage) is not supported yet".into(),
            ))
        }

        /// bufferData(target, ArrayBufferView data, usage).
        fn bufferData_1(&mut self, target: u32, data: IDLBufferSource, usage: u32) -> IDLResult<()> {
            self.context.BufferData(target, &data, usage);
            Ok(())
        }

        /// bufferData(target, ArrayBuffer? data, usage). Blink synthesizes
        /// INVALID_VALUE for null; the engine has no error door, so null
        /// stays the hand-written glue's TypeError.
        fn bufferData_2(
            &mut self,
            target: u32,
            data: Option<IDLBufferSource>,
            usage: u32,
        ) -> IDLResult<()> {
            let Some(data) = data else {
                return Err(IDLException::TypeError(
                    "bufferData(target, null, usage) is not supported yet".into(),
                ));
            };
            self.context.BufferData(target, &data, usage);
            Ok(())
        }

        // Textures.

        fn createTexture(&mut self) -> IDLResult<HostObjectRef> {
            let texture = self.context.CreateTexture();
            Ok(self.Wrap(WebGLObjectKind::Texture, texture))
        }

        fn bindTexture(&mut self, target: u32, texture: Option<HostObjectRef>) -> IDLResult<()> {
            let texture = self.OptionalName(texture, WebGLObjectKind::Texture)?;
            self.context.BindTexture(target, texture);
            Ok(())
        }

        fn texParameteri(&mut self, target: u32, pname: u32, param: i32) -> IDLResult<()> {
            self.context.TexParameteri(target, pname, param);
            Ok(())
        }

        #[allow(clippy::too_many_arguments)]
        fn texImage2D(
            &mut self,
            target: u32,
            level: i32,
            internal_format: i32,
            width: i32,
            height: i32,
            border: i32,
            format: u32,
            kind: u32,
            pixels: Option<IDLBufferSource>,
        ) -> IDLResult<()> {
            self.context.TexImage2D(
                target,
                level,
                internal_format,
                width,
                height,
                border,
                format,
                kind,
                pixels.as_deref(),
            );
            Ok(())
        }

        // Vertex attributes.

        fn enableVertexAttribArray(&mut self, index: u32) -> IDLResult<()> {
            self.context.EnableVertexAttribArray(index);
            Ok(())
        }

        fn vertexAttrib2fv(&mut self, index: u32, values: Vec<f32>) -> IDLResult<()> {
            self.context.VertexAttrib2fv(index, &values);
            Ok(())
        }

        fn vertexAttribPointer(
            &mut self,
            index: u32,
            size: i32,
            kind: u32,
            normalized: bool,
            stride: i32,
            offset: i64,
        ) -> IDLResult<()> {
            self.context
                .VertexAttribPointer(index, size, kind, normalized, stride, ByteOffset(offset));
            Ok(())
        }

        // State.

        fn viewport(&mut self, x: i32, y: i32, width: i32, height: i32) -> IDLResult<()> {
            self.context.Viewport(x, y, width, height);
            Ok(())
        }

        fn scissor(&mut self, x: i32, y: i32, width: i32, height: i32) -> IDLResult<()> {
            self.context.Scissor(x, y, width, height);
            Ok(())
        }

        fn clearColor(&mut self, red: f32, green: f32, blue: f32, alpha: f32) -> IDLResult<()> {
            self.context.ClearColor(red, green, blue, alpha);
            Ok(())
        }

        fn clearDepth(&mut self, depth: f32) -> IDLResult<()> {
            self.context.ClearDepth(f64::from(depth));
            Ok(())
        }

        fn clearStencil(&mut self, stencil: i32) -> IDLResult<()> {
            self.context.ClearStencil(stencil);
            Ok(())
        }

        fn enable(&mut self, capability: u32) -> IDLResult<()> {
            self.context.Enable(capability);
            Ok(())
        }

        fn disable(&mut self, capability: u32) -> IDLResult<()> {
            self.context.Disable(capability);
            Ok(())
        }

        fn depthFunc(&mut self, function: u32) -> IDLResult<()> {
            self.context.DepthFunc(function);
            Ok(())
        }

        fn depthMask(&mut self, flag: bool) -> IDLResult<()> {
            self.context.DepthMask(flag);
            Ok(())
        }

        fn colorMask(&mut self, red: bool, green: bool, blue: bool, alpha: bool) -> IDLResult<()> {
            self.context.ColorMask(red, green, blue, alpha);
            Ok(())
        }

        fn frontFace(&mut self, mode: u32) -> IDLResult<()> {
            self.context.FrontFace(mode);
            Ok(())
        }

        fn cullFace(&mut self, mode: u32) -> IDLResult<()> {
            self.context.CullFace(mode);
            Ok(())
        }

        fn blendEquation(&mut self, mode: u32) -> IDLResult<()> {
            self.context.BlendEquation(mode);
            Ok(())
        }

        fn blendFuncSeparate(
            &mut self,
            source_rgb: u32,
            destination_rgb: u32,
            source_alpha: u32,
            destination_alpha: u32,
        ) -> IDLResult<()> {
            self.context
                .BlendFuncSeparate(source_rgb, destination_rgb, source_alpha, destination_alpha);
            Ok(())
        }

        /// Only the default framebuffer exists in the engine (WebGLFramebuffer
        /// has no interface object yet), as in the hand-written glue.
        fn bindFramebuffer(&mut self, target: u32, framebuffer: Option<HostObjectRef>) -> IDLResult<()> {
            let _ = target;
            if framebuffer.is_some() {
                return Err(IDLException::TypeError(
                    "WebGLFramebuffer is not supported yet".into(),
                ));
            }
            self.context.BindDefaultFramebuffer();
            Ok(())
        }

        // Drawing.

        fn clear(&mut self, mask: u32) -> IDLResult<()> {
            self.context.Clear(mask);
            self.MarkContextChanged();
            Ok(())
        }

        fn drawArrays(&mut self, mode: u32, first: i32, count: i32) -> IDLResult<()> {
            self.context.DrawArrays(mode, first, count);
            self.MarkContextChanged();
            Ok(())
        }

        fn drawElements(&mut self, mode: u32, count: i32, kind: u32, offset: i64) -> IDLResult<()> {
            self.context.DrawElements(mode, count, kind, ByteOffset(offset));
            self.MarkContextChanged();
            Ok(())
        }

        // Uniforms.

        fn uniform1f(&mut self, location: Option<HostObjectRef>, x: f32) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform1f(location, x);
            }
            Ok(())
        }

        fn uniform2f(&mut self, location: Option<HostObjectRef>, x: f32, y: f32) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform2f(location, x, y);
            }
            Ok(())
        }

        fn uniform3f(&mut self, location: Option<HostObjectRef>, x: f32, y: f32, z: f32) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform3f(location, x, y, z);
            }
            Ok(())
        }

        fn uniform4f(
            &mut self,
            location: Option<HostObjectRef>,
            x: f32,
            y: f32,
            z: f32,
            w: f32,
        ) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform4f(location, x, y, z, w);
            }
            Ok(())
        }

        fn uniform1i(&mut self, location: Option<HostObjectRef>, x: i32) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform1i(location, x);
            }
            Ok(())
        }

        fn uniform2i(&mut self, location: Option<HostObjectRef>, x: i32, y: i32) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform2i(location, x, y);
            }
            Ok(())
        }

        fn uniform3i(&mut self, location: Option<HostObjectRef>, x: i32, y: i32, z: i32) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform3i(location, x, y, z);
            }
            Ok(())
        }

        fn uniform4i(
            &mut self,
            location: Option<HostObjectRef>,
            x: i32,
            y: i32,
            z: i32,
            w: i32,
        ) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform4i(location, x, y, z, w);
            }
            Ok(())
        }

        fn uniform1fv(&mut self, location: Option<HostObjectRef>, v: Vec<f32>) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform1fv(location, &v);
            }
            Ok(())
        }

        fn uniform2fv(&mut self, location: Option<HostObjectRef>, v: Vec<f32>) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform2fv(location, &v);
            }
            Ok(())
        }

        fn uniform3fv(&mut self, location: Option<HostObjectRef>, v: Vec<f32>) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform3fv(location, &v);
            }
            Ok(())
        }

        fn uniform4fv(&mut self, location: Option<HostObjectRef>, v: Vec<f32>) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform4fv(location, &v);
            }
            Ok(())
        }

        fn uniform1iv(&mut self, location: Option<HostObjectRef>, v: Vec<i32>) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform1iv(location, &v);
            }
            Ok(())
        }

        fn uniform2iv(&mut self, location: Option<HostObjectRef>, v: Vec<i32>) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform2iv(location, &v);
            }
            Ok(())
        }

        fn uniform3iv(&mut self, location: Option<HostObjectRef>, v: Vec<i32>) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform3iv(location, &v);
            }
            Ok(())
        }

        fn uniform4iv(&mut self, location: Option<HostObjectRef>, v: Vec<i32>) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.Uniform4iv(location, &v);
            }
            Ok(())
        }

        fn uniformMatrix2fv(
            &mut self,
            location: Option<HostObjectRef>,
            transpose: bool,
            array: Vec<f32>,
        ) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.UniformMatrix2fv(location, transpose, &array);
            }
            Ok(())
        }

        fn uniformMatrix3fv(
            &mut self,
            location: Option<HostObjectRef>,
            transpose: bool,
            array: Vec<f32>,
        ) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.UniformMatrix3fv(location, transpose, &array);
            }
            Ok(())
        }

        fn uniformMatrix4fv(
            &mut self,
            location: Option<HostObjectRef>,
            transpose: bool,
            array: Vec<f32>,
        ) -> IDLResult<()> {
            if let Some(location) = self.Location(location)? {
                self.context.UniformMatrix4fv(location, transpose, &array);
            }
            Ok(())
        }

        // Queries.

        /// No extension is exposed yet (the hand-written glue's null).
        fn getExtension(&mut self, name: DOMString) -> IDLResult<HostValue> {
            let _ = name;
            Ok(HostValue::Null(JavaScriptNull))
        }

        /// The values the hand-written glue reported; `desynchronized` keeps
        /// the requested value (canvas_context_creation_attributes_core.h:
        /// 34-39) even if backend admission disabled the effective
        /// low-latency mode.
        fn getContextAttributes(&mut self) -> IDLResult<Option<WebGLContextAttributes>> {
            Ok(Some(WebGLContextAttributes {
                alpha: true,
                antialias: true,
                depth: true,
                desynchronized: self.context.CreationAttributes().desynchronized_specified,
                failIfMajorPerformanceCaveat: false,
                powerPreference: WebGLPowerPreference::Default,
                premultipliedAlpha: true,
                preserveDrawingBuffer: false,
                stencil: true,
                xrCompatible: false,
            }))
        }

        fn getError(&mut self) -> IDLResult<u32> {
            Ok(self.context.GetError())
        }
    };
}

impl WebGLRenderingContextImpl for WebGLContextBinding<'_> {
    webgl_base_members!();
}

impl WebGL2RenderingContextImpl for WebGLContextBinding<'_> {
    webgl_base_members!();

    // WebGL2RenderingContextBase.

    fn uniform1ui(&mut self, location: Option<HostObjectRef>, v0: u32) -> IDLResult<()> {
        if let Some(location) = self.Location(location)? {
            self.context.Uniform1ui(location, v0);
        }
        Ok(())
    }

    fn uniform2ui(&mut self, location: Option<HostObjectRef>, v0: u32, v1: u32) -> IDLResult<()> {
        if let Some(location) = self.Location(location)? {
            self.context.Uniform2ui(location, v0, v1);
        }
        Ok(())
    }

    fn uniform3ui(
        &mut self,
        location: Option<HostObjectRef>,
        v0: u32,
        v1: u32,
        v2: u32,
    ) -> IDLResult<()> {
        if let Some(location) = self.Location(location)? {
            self.context.Uniform3ui(location, v0, v1, v2);
        }
        Ok(())
    }

    fn uniform4ui(
        &mut self,
        location: Option<HostObjectRef>,
        v0: u32,
        v1: u32,
        v2: u32,
        v3: u32,
    ) -> IDLResult<()> {
        if let Some(location) = self.Location(location)? {
            self.context.Uniform4ui(location, v0, v1, v2, v3);
        }
        Ok(())
    }

    fn uniform1uiv(
        &mut self,
        location: Option<HostObjectRef>,
        v: Vec<u32>,
        src_offset: u32,
        src_length: u32,
    ) -> IDLResult<()> {
        if let (Some(location), Some(values)) =
            (self.Location(location)?, SubSpan(&v, src_offset, src_length))
        {
            self.context.Uniform1uiv(location, values);
        }
        Ok(())
    }

    fn uniform2uiv(
        &mut self,
        location: Option<HostObjectRef>,
        v: Vec<u32>,
        src_offset: u32,
        src_length: u32,
    ) -> IDLResult<()> {
        if let (Some(location), Some(values)) =
            (self.Location(location)?, SubSpan(&v, src_offset, src_length))
        {
            self.context.Uniform2uiv(location, values);
        }
        Ok(())
    }

    fn uniform3uiv(
        &mut self,
        location: Option<HostObjectRef>,
        v: Vec<u32>,
        src_offset: u32,
        src_length: u32,
    ) -> IDLResult<()> {
        if let (Some(location), Some(values)) =
            (self.Location(location)?, SubSpan(&v, src_offset, src_length))
        {
            self.context.Uniform3uiv(location, values);
        }
        Ok(())
    }

    fn uniform4uiv(
        &mut self,
        location: Option<HostObjectRef>,
        v: Vec<u32>,
        src_offset: u32,
        src_length: u32,
    ) -> IDLResult<()> {
        if let (Some(location), Some(values)) =
            (self.Location(location)?, SubSpan(&v, src_offset, src_length))
        {
            self.context.Uniform4uiv(location, values);
        }
        Ok(())
    }

    fn createVertexArray(&mut self) -> IDLResult<HostObjectRef> {
        let vertex_array = self.context.CreateVertexArray();
        Ok(self.Wrap(WebGLObjectKind::VertexArrayObject, vertex_array))
    }

    fn bindVertexArray(&mut self, vertex_array: Option<HostObjectRef>) -> IDLResult<()> {
        let vertex_array = self.OptionalName(vertex_array, WebGLObjectKind::VertexArrayObject)?;
        self.context.BindVertexArray(vertex_array);
        Ok(())
    }

    /// WebGL2RenderingContextBase::drawBuffers
    /// (webgl2_rendering_context_base.cc:3330-3383): the engine validates
    /// the buffers against the bound (default) framebuffer.
    fn drawBuffers(&mut self, buffers: Vec<u32>) -> IDLResult<()> {
        self.context.DrawBuffers(&buffers);
        Ok(())
    }
}

/// WebGLRenderingContextBase::getParameter
/// (webgl_rendering_context_base.cc:3990-4200) and readPixels
/// (webgl_rendering_context_base.cc:5273-5345), host members of the
/// generated contexts ([CallWith=ScriptState] / a [ViewReference] view):
/// the facade prepares them here and runs the continuation with the realm
/// runtime, which creates getParameter's typed-array results
/// (GetWebGLIntArrayParameter / GetWebGLFloatArrayParameter,
/// webgl_rendering_context_base.cc:8041-8085: a new DOMInt32Array /
/// DOMFloat32Array per call) and fills readPixels' destination view.
/// `None` for any other member or receiver.
pub fn PrepareContextMember(
    contexts: &WebGLContexts,
    context_id: HostObjectId,
    member: &str,
    arguments: &[HostValue],
) -> Option<javascript::javascript_runtime::HostContinuation> {
    let context = contexts.Context(context_id)?;
    match member {
        "getParameter" => {
            let pname = match arguments.first() {
                Some(HostValue::Number(value)) => *value as u32,
                _ => return Some(Box::new(|_| webapi_bindings::host_result::type_error("Illegal invocation"))),
            };
            let result =
                crate::rendering_context::CallWebGLContext(&context, member, arguments, &mut || {});
            let kind = match pname {
                webgl::VIEWPORT | webgl::SCISSOR_BOX => "Int32Array",
                webgl::ALIASED_POINT_SIZE_RANGE | webgl::ALIASED_LINE_WIDTH_RANGE => "Float32Array",
                _ => return Some(Box::new(move |_| result)),
            };
            Some(Box::new(move |runtime| match &result.value {
                HostValue::Bytes(bytes) => runtime.CreateTypedArray(kind, bytes),
                _ => result,
            }))
        }
        "readPixels" => {
            let number = |index: usize| match arguments.get(index) {
                Some(HostValue::Number(value)) => *value,
                _ => 0.0,
            };
            let (x, y, width, height) =
                (number(0) as i32, number(1) as i32, number(2) as i32, number(3) as i32);
            let (format, kind) = (number(4) as u32, number(5) as u32);
            let pixels = arguments.get(6).cloned().unwrap_or_default();
            Some(Box::new(move |runtime| {
                // ReadPixelsHelper: a null destination is INVALID_VALUE.
                let destination = match &pixels {
                    HostValue::Null(_) | HostValue::Undefined(_) => None,
                    view => Some((view, runtime.TypedArrayInfo(view).unwrap_or(("DataView", 0)))),
                };
                let Some((view, (view_type, byte_length))) = destination else {
                    context.ReadPixels(x, y, width, height, format, kind, None);
                    return HostResult::default();
                };
                if let Some(bytes) = context.ReadPixels(
                    x,
                    y,
                    width,
                    height,
                    format,
                    kind,
                    Some((view_type, byte_length)),
                ) {
                    runtime.WriteTypedArray(view, &bytes);
                }
                HostResult::default()
            }))
        }
        _ => None,
    }
}

/// Whether wrapper `id` implements `interface`: the receiver and argument
/// brand checks of the generated bootstrap (`__domHasInterface`) for WebGL
/// contexts and objects; `None` when `id` is no WebGL wrapper.
pub fn Implements(contexts: &WebGLContexts, id: HostObjectId, interface: &str) -> Option<bool> {
    contexts.Implements(id, interface)
}

/// Dispatch one generated-member host call on context wrapper
/// `context_id`. `None` when `context_id` is no context, or when its
/// interface binds `member` natively for no `operation` (host members and
/// the hand-written ones: the caller continues with [`CallHostMember`]).
pub fn Dispatch(
    contexts: &WebGLContexts,
    context_id: HostObjectId,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
    notify_dirty: &mut dyn FnMut(),
) -> Option<HostResult> {
    let interface = contexts.InterfaceName(context_id)?;
    let mut binding = WebGLContextBinding::new(contexts, context_id, notify_dirty)?;
    match interface {
        "WebGL2RenderingContext" => crate::idl::DispatchWebGL2RenderingContext(
            &mut binding,
            operation,
            member,
            arguments,
        ),
        _ => crate::idl::DispatchWebGLRenderingContext(&mut binding, operation, member, arguments),
    }
}

/// The host-answered context members: the generated `host` members
/// getActiveUniform, getActiveAttrib and getShaderPrecisionFormat (whose
/// WebGLActiveInfo / WebGLShaderPrecisionFormat stay plain records);
/// getParameter and readPixels are prepared with the runtime
/// ([`PrepareContextMember`]). WebGL object wrapper arguments resolve to
/// their engine names, then `rendering_context::CallWebGLContext` answers
/// as before. Any other member is unhandled.
pub fn CallHostMember(
    contexts: &WebGLContexts,
    context_id: HostObjectId,
    member: &str,
    arguments: &[HostValue],
    notify_dirty: &mut dyn FnMut(),
) -> HostResult {
    if !matches!(
        member,
        "getActiveUniform" | "getActiveAttrib" | "getShaderPrecisionFormat"
    ) {
        return unhandled();
    }
    let Some(context) = contexts.Context(context_id) else {
        return unhandled();
    };
    let arguments: Vec<HostValue> = arguments
        .iter()
        .map(|value| {
            WrapperId(value)
                .and_then(|id| contexts.Object(id))
                .map_or_else(|| value.clone(), |object| HostValue::Number(f64::from(object.name)))
        })
        .collect();
    crate::rendering_context::CallWebGLContext(&context, member, &arguments, notify_dirty)
}

/// The wrapper id of a host object argument (lent with its native owner or
/// not).
fn WrapperId(value: &HostValue) -> Option<HostObjectId> {
    match value {
        HostValue::Object(object) => Some(object.id),
        HostValue::Retained(_, inner) => WrapperId(inner),
        _ => None,
    }
}
