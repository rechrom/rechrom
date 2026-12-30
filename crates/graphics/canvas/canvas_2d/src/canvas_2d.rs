//! CanvasRenderingContext2D, Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! modules/canvas/canvas2d/canvas_rendering_context_2d.cc,
//! base_rendering_context_2d.cc and canvas_2d_recorder_context.cc (the
//! state stack, transforms, styles, paths, rect / path / image / text draws
//! and the Draw / CompositedDraw paint pipeline), plus the drawElementImage
//! default image-paint receiver (base_rendering_context_2d.cc:1483-1568).
//!
//! The context records its draws as [`Canvas2DOp`]s (Blink records cc
//! PaintOps into the MemoryManagedPaintRecorder) and the injected
//! [`Canvas2DBackend`] plays them into the canvas resource (Blink's
//! CanvasResourceProvider raster playback) when the frame is published,
//! pixels are read back or the recording grows large. After each flush the
//! next recording starts with the state stack's matrix and clips
//! (BaseRenderingContext2D::RestoreMatrixClipStack).
use crate::canvas_exception::CanvasException;
use crate::canvas_gradient::{CanvasGradient, CanvasGradientShader};
use crate::canvas_path::CanvasPath;
use crate::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha, CanvasPattern, CanvasPatternShader};
use crate::canvas_rendering_context_2d_state::*;
use crate::canvas_style::{CanvasColor, CanvasColorParseResult, CanvasStyle, ParseColorOrCurrentColor};
use crate::image_data::ImageDataBuffer;
use crate::path_builder::{AffineTransformToSkMatrix, Path};
use crate::text_metrics::{Canvas2DTextExtent, GetFontBaseline, TextMetrics};
use crate::{draw_element_image::*, *};
use font_engine::embedder::PlainTextPaint;
use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::{TextDirection, WindRule};
use gfx::{PointF, RectF, SizeF};
use skia::include::core::SkPathTypes::SkPathFillType;
use std::{cell::RefCell, rc::Rc, sync::Arc};

/// The services a 2D context reaches outside the canvas engine: its canvas
/// element's document (drawElementImage), the element's computed style for
/// fonts, `currentcolor` and `direction: inherit`, and the font engine
/// that shapes canvas text. Implemented by the embedding (browser).
pub trait Canvas2DHost: DrawElementImageGeometryHost {
    fn HasDocumentView(&self) -> bool;
    fn CanvasDrawElementEnabled(&self) -> bool;
    fn ElementCanvasTransformEnabled(&self) -> bool;
    /// Source GetChildPaintRecord includes the call-time nested canvas snapshots.
    fn GetChildPaintRecord(
        &self,
        element: CanvasElementIdentity,
    ) -> Option<PublishedCanvasChildRecord>;
    /// CanvasRenderingContext::DidDraw -> HTMLCanvasElement::DidDraw: the
    /// canvas's paint is invalid and a frame is wanted.
    fn DidDraw(&self);
    /// CanvasRenderingContext2D::setFont's parse and compute
    /// (CanvasFontCache::ParseFont, then StyleEngine::ComputeFont over the
    /// canvas element's style, or the default style for a canvas without
    /// one): the serialized font and its FontDescription, or None for a
    /// string that is not a valid `font` value.
    fn ResolveFont(&self, _font: &str) -> Option<Canvas2DFont> {
        None
    }
    /// PlainTextPainter over the document's FontEngine: the shaped glyph
    /// runs of `text` (already space-normalized) in `font`, with the primary
    /// font's ascent and descent. None when the font engine cannot shape.
    fn ShapeText(
        &self,
        _font: &Canvas2DFont,
        _text: &[u16],
        _direction: TextDirection,
    ) -> Option<Canvas2DShapedText> {
        None
    }
    /// The canvas element's computed `color` (black without computed style).
    fn CurrentColor(&self) -> CanvasColor {
        CanvasColor::BLACK
    }
    /// The canvas element's computed `direction`, for `direction: inherit`.
    fn InheritedDirection(&self) -> TextDirection {
        TextDirection::kLtr
    }
}

/// One shaped canvas string (PlainTextPainter's result and the primary
/// font's vertical metrics).
pub struct Canvas2DShapedText {
    /// The glyph runs, positioned relative to the text origin.
    pub paint: Rc<PlainTextPaint>,
    pub ascent: f32,
    pub descent: f32,
}

/// The canvas resource provider the recorder plays into. The receiving
/// package owns its raster allocation and PaintOp execution, never a DOM
/// owner.
pub trait Canvas2DBackend {
    /// Capability admission for the effective desynchronized attribute. CPU
    /// snapshot backends do not provide independently presented surfaces.
    fn SupportsLowLatencyPresentation(&self) -> bool {
        false
    }
    /// Resize and clear the resource (transparent, or opaque black for an
    /// opaque context).
    fn Reshape(&mut self, width: u32, height: u32) -> std::io::Result<()>;
    /// Play `ops` into the resource. Each playback starts from the identity
    /// matrix and no clip.
    fn Playback(&mut self, ops: &[Canvas2DOp]) -> std::io::Result<()>;
    /// The resource's current pixels: premultiplied RGBA8.
    fn Snapshot(&self) -> Option<CanvasPixelSnapshot>;
    /// CanvasResourceProvider::ReadPixels for getImageData: the
    /// unpremultiplied RGBA8 pixels of the `width` x `height` rectangle at
    /// (x, y); pixels outside the resource are transparent black.
    fn ReadPixels(&mut self, x: i32, y: i32, width: u32, height: u32) -> Option<Vec<u8>>;
    /// CanvasResourceProvider::WritePixels for putImageData: replace the
    /// `width` x `height` rectangle at (x, y), which lies inside the
    /// resource, with unpremultiplied RGBA8 `pixels` (row stride width * 4).
    fn WritePixels(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> std::io::Result<()>;
}
pub trait Canvas2DBackendFactory {
    fn Create(&self, width: u32, height: u32, alpha: bool) -> Option<Box<dyn Canvas2DBackend>>;
}

/// cc::PaintFlags::Style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canvas2DPaintStyle {
    Fill,
    Stroke,
}

/// The paint's colour source: a colour, or a gradient / pattern shader.
#[derive(Clone)]
pub enum Canvas2DShader {
    Color(CanvasColor),
    Gradient(Arc<CanvasGradientShader>),
    Pattern(Arc<CanvasPatternShader>),
}

/// The stroke half of the paint (StrokeData::SetupPaint): width, cap,
/// join, miter limit and the dash path effect (empty `dash`: solid).
#[derive(Clone, Debug, PartialEq)]
pub struct Canvas2DStroke {
    pub width: f32,
    pub cap: LineCap,
    pub join: LineJoin,
    pub miter_limit: f32,
    pub dash: Vec<f32>,
    pub dash_offset: f32,
}

/// The shadow the paint's draw looper (or drop-shadow image filter) draws:
/// DrawLooperBuilder::AddShadow(offset, sigma, color,
/// kShadowIgnoresTransforms, kShadowRespectsAlpha). The offset is in
/// device pixels, unaffected by the CTM; the colour's alpha is multiplied
/// by the paint's alpha and the drawn coverage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Canvas2DShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    /// BlurRadiusToStdDev(shadowBlur): half the blur radius.
    pub blur_sigma: f32,
    pub color: CanvasColor,
}

/// CanvasRenderingContext2DState::ShadowMode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canvas2DShadowMode {
    /// The shadow (when `shadow` is set), then the foreground.
    ShadowAndForeground,
    /// Only the shadow; nothing when `shadow` is None (EmptyDrawLooper).
    ShadowOnly,
    ForegroundOnly,
}

/// The cc::PaintFlags CanvasRenderingContext2DState::GetFlags returns.
#[derive(Clone)]
pub struct Canvas2DPaint {
    pub style: Canvas2DPaintStyle,
    /// None for image paint: the image itself is the source.
    pub shader: Option<Canvas2DShader>,
    /// globalAlpha, applied on top of the shader's own alpha.
    pub global_alpha: f32,
    pub blend_mode: Canvas2DBlendMode,
    pub stroke: Option<Canvas2DStroke>,
    pub shadow: Option<Canvas2DShadow>,
    pub shadow_mode: Canvas2DShadowMode,
    pub anti_alias: bool,
    /// Image / pattern sampling: None when imageSmoothingEnabled is false
    /// (nearest neighbour).
    pub image_smoothing: Option<ImageSmoothingQuality>,
}

/// One recorded paint operation (the cc PaintOp the recorder canvas
/// receives).
pub enum Canvas2DOp {
    /// SaveOp.
    Save,
    /// RestoreOp.
    Restore,
    /// SetMatrixOp: replace the current matrix.
    SetMatrix(AffineTransform),
    /// ClipPathOp(kIntersect): the path carries its fill type.
    ClipPath { path: Path, anti_alias: bool },
    /// SaveLayerOp over the whole clip, composited with `blend_mode`
    /// (CompositedDraw's layer).
    SaveLayer { blend_mode: Canvas2DBlendMode },
    /// SkCanvas::clear: every pixel inside the clip, ignoring the matrix.
    Clear(CanvasColor),
    /// DrawRectOp.
    DrawRect { rect: RectF, paint: Canvas2DPaint },
    /// DrawPathOp: the path carries its fill type.
    DrawPath { path: Path, paint: Canvas2DPaint },
    /// DrawImageRectOp with kFast_SrcRectConstraint.
    DrawImageRect {
        image: Canvas2DImage,
        src: RectF,
        dst: RectF,
        paint: Canvas2DPaint,
    },
    /// PlainTextPainter's DrawTextBlobOps at `origin`; with maxWidth the
    /// text is drawn under save / translate(origin) / scale(scale_x, 1).
    DrawText {
        origin: PointF,
        scale_x: Option<f32>,
        text: Rc<PlainTextPaint>,
        paint: Canvas2DPaint,
    },
    /// drawElementImage's default image paint: the child record drawn under
    /// `transform` (which replaces the matrix for this draw) with
    /// globalAlpha isolated in a layer.
    DrawElementImage {
        transform: gfx::Transform,
        global_alpha: f32,
        draw: ElementImageDraw<CanvasRecord>,
    },
}

impl Canvas2DOp {
    fn IsDraw(&self) -> bool {
        !matches!(
            self,
            Self::Save | Self::Restore | Self::SetMatrix(_) | Self::ClipPath { .. }
        )
    }
}

/// CanvasRenderingContext2DState::PaintType.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PaintType {
    Fill,
    Stroke,
    Image,
}

/// A recording beyond this many ops is flushed (Blink flushes a recording
/// past kMaxRecordedOpBytes).
const MAX_RECORDED_OPS: usize = 8192;

/// "10px sans-serif" (canvas_rendering_context_2d.cc kDefaultFont).
pub const DEFAULT_CANVAS_FONT: &str = "10px sans-serif";

struct State {
    width: u32,
    height: u32,
    alpha: bool,
    revision: u64,
    lost: bool,
    backend: Box<dyn Canvas2DBackend>,
    states: Vec<CanvasRenderingContext2DState>,
    path: CanvasPath,
    commands: Vec<Canvas2DOp>,
    has_pending_draws: bool,
    origin_clean: bool,
    /// The premultiplied front buffer of `revision`, once taken.
    snapshot: Option<(u64, Arc<image_resource::PixelBuffer>)>,
}

impl State {
    fn Current(&self) -> &CanvasRenderingContext2DState {
        self.states.last().expect("initial canvas state")
    }
    fn CurrentMut(&mut self) -> &mut CanvasRenderingContext2DState {
        self.states.last_mut().expect("initial canvas state")
    }

    /// BaseRenderingContext2D::RestoreMatrixClipStack: the next recording
    /// starts with one save per state, its device-space clips and matrix.
    fn RestoreMatrixClipStack(&mut self) {
        let mut previous = AffineTransform::default();
        let mut ops = Vec::new();
        for state in &self.states {
            ops.push(Canvas2DOp::Save);
            if state.HasClip() {
                if !previous.IsIdentity() {
                    ops.push(Canvas2DOp::SetMatrix(AffineTransform::default()));
                    previous = AffineTransform::default();
                }
                for clip in &state.clip_list {
                    ops.push(Canvas2DOp::ClipPath {
                        path: clip.path.clone(),
                        anti_alias: clip.anti_alias,
                    });
                }
            }
            if state.transform != previous {
                ops.push(Canvas2DOp::SetMatrix(state.transform));
                previous = state.transform;
            }
        }
        self.commands = ops;
    }

    /// Play the recording into the resource (FlushRecording).
    fn Flush(&mut self) -> std::io::Result<()> {
        let result = if self.has_pending_draws && !self.lost {
            let commands = std::mem::take(&mut self.commands);
            self.backend.Playback(&commands)
        } else {
            Ok(())
        };
        self.has_pending_draws = false;
        self.RestoreMatrixClipStack();
        if result.is_err() {
            self.lost = true;
        }
        result
    }

    fn SetTransform(&mut self, transform: AffineTransform) {
        self.CurrentMut().transform = transform;
        self.path.SetTransform(transform);
        self.commands.push(Canvas2DOp::SetMatrix(transform));
    }
}

/// The API handle and HTMLCanvasElement context retain the same owner, as
/// CanvasRenderingContext2D is both the script object and the element's
/// context.
#[derive(Clone)]
pub struct CanvasRenderingContext2D {
    state: Rc<RefCell<State>>,
    host: Rc<dyn Canvas2DHost>,
    creation_attributes: CanvasContextCreationAttributesCore,
}

/// SkPath with `rule`'s fill type (Path::SetWindRule on a copy).
fn PathWithWindRule(path: &Path, rule: WindRule) -> Path {
    let mut sk_path = path.GetSkPath().clone();
    sk_path.setFillType(match rule {
        WindRule::RULE_EVENODD => SkPathFillType::kEvenOdd,
        WindRule::RULE_NONZERO => SkPathFillType::kWinding,
    });
    Path::FromSkPath(sk_path)
}

fn Rect(x: f32, y: f32, width: f32, height: f32) -> RectF {
    RectF::new(PointF::new(x, y), SizeF::new(width, height))
}

/// ValidateRectForCanvas (base_rendering_context_2d.cc): finite, and not
/// both dimensions zero.
fn ValidateRectForCanvas(x: f64, y: f64, width: f64, height: f64) -> bool {
    x.is_finite()
        && y.is_finite()
        && width.is_finite()
        && height.is_finite()
        && (width != 0.0 || height != 0.0)
}

/// AdjustRectForCanvas: a negative width or height flips the rect.
fn AdjustRectForCanvas(x: &mut f64, y: &mut f64, width: &mut f64, height: &mut f64) {
    if *width < 0.0 {
        *width = -*width;
        *x -= *width;
    }
    if *height < 0.0 {
        *height = -*height;
        *y -= *height;
    }
}

/// ClampTo<float>.
fn ClampToFloat(value: f64) -> f32 {
    value.clamp(f32::MIN as f64, f32::MAX as f64) as f32
}

/// The rect (x, y, w, h) with a negative extent flipped (NormalizeRect).
fn NormalizeRect(x: f64, y: f64, width: f64, height: f64) -> (f32, f32, f32, f32) {
    let (mut x, mut y, mut width, mut height) = (x, y, width, height);
    AdjustRectForCanvas(&mut x, &mut y, &mut width, &mut height);
    (ClampToFloat(x), ClampToFloat(y), ClampToFloat(width), ClampToFloat(height))
}

impl CanvasRenderingContext2D {
    // ---------------------------------------------------------------
    // Context facts.

    /// The canvas's width and height (the resource size).
    pub fn CanvasSizeU32(&self) -> (u32, u32) {
        let s = self.state.borrow();
        (s.width, s.height)
    }
    /// getContextAttributes (the accepted creation attributes).
    pub fn CreationAttributes(&self) -> CanvasContextCreationAttributesCore {
        self.creation_attributes
    }
    /// isContextLost.
    pub fn IsContextLost(&self) -> bool {
        self.state.borrow().lost
    }
    /// The canvas's origin-clean flag as this context maintains it.
    pub fn OriginClean(&self) -> bool {
        self.state.borrow().origin_clean
    }
    fn SetOriginTainted(&self) {
        self.state.borrow_mut().origin_clean = false;
    }

    /// Record `op`, count the draw and notify the canvas
    /// (Canvas2DRecorderContext::DidDraw -> HTMLCanvasElement::DidDraw).
    fn DidDraw(&self) {
        {
            let mut s = self.state.borrow_mut();
            s.has_pending_draws = true;
            s.snapshot = None;
            s.revision = s.revision.checked_add(1).expect("canvas content revision overflow");
            if s.commands.len() > MAX_RECORDED_OPS {
                let _ = s.Flush();
            }
        }
        self.host.DidDraw();
    }

    /// Play the pending recording into the resource.
    pub fn Flush(&self) -> std::io::Result<()> {
        self.state.borrow_mut().Flush()
    }

    /// The canvas's current front buffer as an image source (HTMLCanvasElement::
    /// GetSourceImageForCanvas -> Snapshot): premultiplied RGBA8 of the
    /// current content revision. None for a zero-sized or lost canvas.
    pub fn SnapshotImage(&self) -> Option<Canvas2DImage> {
        let mut s = self.state.borrow_mut();
        if s.width == 0 || s.height == 0 || s.lost {
            return None;
        }
        let cached = match &s.snapshot {
            Some((revision, pixels)) if *revision == s.revision && !s.has_pending_draws => {
                Some(pixels.clone())
            }
            _ => None,
        };
        let pixels = match cached {
            Some(pixels) => pixels,
            None => {
                s.Flush().ok()?;
                let snapshot = s.backend.Snapshot()?;
                let pixels = snapshot.IntoTightlyPackedPixels()?;
                let revision = s.revision;
                s.snapshot = Some((revision, pixels.clone()));
                pixels
            }
        };
        let origin_clean = s.origin_clean;
        Canvas2DImage::new(s.width, s.height, pixels, Canvas2DImageAlpha::Premultiplied, origin_clean)
    }

    /// The wrapper identity of this context (its shared state's address):
    /// an OffscreenCanvas's 2D context has no canvas element owner.
    pub fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.state) as *const () as usize
    }

    /// OffscreenCanvasRenderingContext2D::TransferToImageBitmap
    /// (offscreen_canvas_rendering_context_2d.cc): the current frame, then a
    /// transparent black bitmap; the state stack (matrix, clips, styles) and
    /// the current path stay. None for a zero-sized or lost context.
    pub fn TransferToImageBitmap(&self) -> Option<Canvas2DImage> {
        let image = self.SnapshotImage()?;
        {
            let mut s = self.state.borrow_mut();
            let (width, height) = (s.width, s.height);
            s.commands.clear();
            s.has_pending_draws = false;
            s.snapshot = None;
            s.lost = s.backend.Reshape(width, height).is_err();
            s.RestoreMatrixClipStack();
            s.revision = s.revision.checked_add(1).expect("canvas content revision overflow");
        }
        self.host.DidDraw();
        Some(image)
    }

    // ---------------------------------------------------------------
    // CanvasState: save / restore / reset.

    /// BaseRenderingContext2D::save.
    pub fn save(&self) {
        let mut s = self.state.borrow_mut();
        // The copy keeps the parent's clips: a state's clip list accumulates
        // on its parent's (CanvasRenderingContext2DState's copy constructor).
        let state = s.Current().clone();
        s.states.push(state);
        s.commands.push(Canvas2DOp::Save);
    }

    /// BaseRenderingContext2D::restore.
    pub fn restore(&self) {
        let mut s = self.state.borrow_mut();
        if s.states.len() <= 1 {
            return;
        }
        // The path stays in device space across the state change.
        let old = s.Current().transform;
        if old.IsInvertible() {
            s.path.GetModifiablePath().Transform(&old);
        }
        s.states.pop();
        let new = s.Current().transform;
        s.path.SetTransform(new);
        if new.IsInvertible() {
            s.path.GetModifiablePath().Transform(&new.Inverse());
        }
        s.commands.push(Canvas2DOp::Restore);
    }

    /// CanvasRenderingContext2D::reset (BaseRenderingContext2D::
    /// ResetInternal): the default state, an empty path, a cleared canvas.
    pub fn reset(&self) {
        {
            let mut s = self.state.borrow_mut();
            s.states = vec![CanvasRenderingContext2DState::default()];
            s.path = CanvasPath::new();
            s.commands.clear();
            s.has_pending_draws = false;
            s.RestoreMatrixClipStack();
            let alpha = s.alpha;
            s.commands.push(Canvas2DOp::Clear(if alpha {
                CanvasColor::TRANSPARENT
            } else {
                CanvasColor::BLACK
            }));
            s.origin_clean = true;
        }
        self.DidDraw();
    }

    // ---------------------------------------------------------------
    // CanvasTransform.

    /// The current transform as (a, b, c, d, e, f) (getTransform's matrix).
    pub fn getTransform(&self) -> [f64; 6] {
        let t = self.state.borrow().Current().transform;
        [t.A(), t.B(), t.C(), t.D(), t.E(), t.F()]
    }

    /// BaseRenderingContext2D::scale.
    pub fn scale(&self, sx: f64, sy: f64) {
        if !sx.is_finite() || !sy.is_finite() {
            return;
        }
        let mut s = self.state.borrow_mut();
        let old = s.Current().transform;
        let mut new = old;
        new.Scale(sx, sy);
        if new == old {
            return;
        }
        let was_invertible = old.IsInvertible();
        s.SetTransform(new);
        if !new.IsInvertible() || !was_invertible {
            return;
        }
        let mut inverse = AffineTransform::default();
        inverse.Scale(1.0 / sx, 1.0 / sy);
        s.path.GetModifiablePath().Transform(&inverse);
    }

    /// BaseRenderingContext2D::rotate.
    pub fn rotate(&self, angle_in_radians: f64) {
        if !angle_in_radians.is_finite() {
            return;
        }
        let mut s = self.state.borrow_mut();
        let old = s.Current().transform;
        let mut new = old;
        new.RotateRadians(angle_in_radians);
        if new == old {
            return;
        }
        let was_invertible = old.IsInvertible();
        s.SetTransform(new);
        if !new.IsInvertible() || !was_invertible {
            return;
        }
        let mut inverse = AffineTransform::default();
        inverse.RotateRadians(-angle_in_radians);
        s.path.GetModifiablePath().Transform(&inverse);
    }

    /// BaseRenderingContext2D::translate.
    pub fn translate(&self, tx: f64, ty: f64) {
        if !tx.is_finite() || !ty.is_finite() {
            return;
        }
        let mut s = self.state.borrow_mut();
        if !s.Current().transform.IsInvertible() {
            return;
        }
        let old = s.Current().transform;
        let mut new = old;
        new.Translate(tx, ty);
        if new == old {
            return;
        }
        s.SetTransform(new);
        if !new.IsInvertible() {
            return;
        }
        let mut inverse = AffineTransform::default();
        inverse.Translate(-tx, -ty);
        s.path.GetModifiablePath().Transform(&inverse);
    }

    /// BaseRenderingContext2D::transform.
    pub fn transform(&self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) {
        if ![a, b, c, d, e, f].iter().all(|v| v.is_finite()) {
            return;
        }
        let transform = AffineTransform::new(a, b, c, d, e, f);
        let mut s = self.state.borrow_mut();
        let old = s.Current().transform;
        let mut new = old;
        new.PreConcat(transform);
        if new == old {
            return;
        }
        let was_invertible = old.IsInvertible();
        s.SetTransform(new);
        if !new.IsInvertible() || !was_invertible {
            return;
        }
        s.path.GetModifiablePath().Transform(&transform.Inverse());
    }

    /// BaseRenderingContext2D::resetTransform.
    pub fn resetTransform(&self) {
        let mut s = self.state.borrow_mut();
        let ctm = s.Current().transform;
        let invertible = ctm.IsInvertible();
        if ctm.IsIdentity() && invertible {
            return;
        }
        s.SetTransform(AffineTransform::default());
        if invertible {
            s.path.GetModifiablePath().Transform(&ctm);
        }
    }

    /// BaseRenderingContext2D::setTransform(a, b, c, d, e, f).
    pub fn setTransform(&self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) {
        if ![a, b, c, d, e, f].iter().all(|v| v.is_finite()) {
            return;
        }
        self.resetTransform();
        self.transform(a, b, c, d, e, f);
    }

    // ---------------------------------------------------------------
    // CanvasCompositing, CanvasImageSmoothing, CanvasShadowStyles,
    // CanvasFilters.

    pub fn globalAlpha(&self) -> f64 {
        self.state.borrow().Current().global_alpha
    }
    /// setGlobalAlpha: values outside [0, 1] (and NaN) are ignored.
    pub fn setGlobalAlpha(&self, alpha: f64) {
        if (0.0..=1.0).contains(&alpha) {
            self.state.borrow_mut().CurrentMut().global_alpha = alpha;
        }
    }
    pub fn globalCompositeOperation(&self) -> String {
        self.state.borrow().Current().global_composite.GlobalCompositeOperationName().into()
    }
    pub fn setGlobalCompositeOperation(&self, operation: &str) {
        if let Some(mode) = Canvas2DBlendMode::ParseGlobalCompositeOperation(operation) {
            self.state.borrow_mut().CurrentMut().global_composite = mode;
        }
    }
    pub fn imageSmoothingEnabled(&self) -> bool {
        self.state.borrow().Current().image_smoothing_enabled
    }
    pub fn setImageSmoothingEnabled(&self, enabled: bool) {
        self.state.borrow_mut().CurrentMut().image_smoothing_enabled = enabled;
    }
    pub fn imageSmoothingQuality(&self) -> &'static str {
        self.state.borrow().Current().image_smoothing_quality.Name()
    }
    pub fn setImageSmoothingQuality(&self, quality: &str) {
        if let Some(quality) = ImageSmoothingQuality::Parse(quality) {
            self.state.borrow_mut().CurrentMut().image_smoothing_quality = quality;
        }
    }
    pub fn shadowOffsetX(&self) -> f64 {
        self.state.borrow().Current().shadow_offset_x
    }
    pub fn setShadowOffsetX(&self, x: f64) {
        if x.is_finite() {
            self.state.borrow_mut().CurrentMut().shadow_offset_x = x;
        }
    }
    pub fn shadowOffsetY(&self) -> f64 {
        self.state.borrow().Current().shadow_offset_y
    }
    pub fn setShadowOffsetY(&self, y: f64) {
        if y.is_finite() {
            self.state.borrow_mut().CurrentMut().shadow_offset_y = y;
        }
    }
    pub fn shadowBlur(&self) -> f64 {
        self.state.borrow().Current().shadow_blur
    }
    pub fn setShadowBlur(&self, blur: f64) {
        if blur.is_finite() && blur >= 0.0 {
            self.state.borrow_mut().CurrentMut().shadow_blur = blur;
        }
    }
    pub fn shadowColor(&self) -> String {
        self.state.borrow().Current().shadow_color.SerializeAsCanvasColor()
    }
    /// setShadowColor: an unparsable string is ignored; `currentcolor` is
    /// the canvas's computed colour.
    pub fn setShadowColor(&self, color: &str) {
        let Some(parsed) = ParseColorOrCurrentColor(color) else {
            return;
        };
        let color = match parsed {
            CanvasColorParseResult::Color(color) => color,
            CanvasColorParseResult::CurrentColor => self.host.CurrentColor(),
        };
        self.state.borrow_mut().CurrentMut().shadow_color = color;
    }
    pub fn filter(&self) -> String {
        self.state.borrow().Current().unparsed_filter.clone()
    }
    /// setFilter: the string is kept for the getter. Canvas filters are not
    /// applied yet (StateHasFilter stays false).
    pub fn setFilter(&self, filter: &str) {
        if !filter.is_empty() {
            self.state.borrow_mut().CurrentMut().unparsed_filter = filter.into();
        }
    }

    // ---------------------------------------------------------------
    // CanvasFillStrokeStyles.

    pub fn strokeStyle(&self) -> CanvasStyle {
        self.state.borrow().Current().stroke_style.clone()
    }
    pub fn fillStyle(&self) -> CanvasStyle {
        self.state.borrow().Current().fill_style.clone()
    }
    fn ResolveStyleString(&self, value: &str) -> Option<CanvasStyle> {
        Some(CanvasStyle::Color(match ParseColorOrCurrentColor(value)? {
            CanvasColorParseResult::Color(color) => color,
            CanvasColorParseResult::CurrentColor => self.host.CurrentColor(),
        }))
    }
    /// setStrokeStyle with a string: an unparsable colour is ignored.
    pub fn setStrokeStyleString(&self, value: &str) {
        if let Some(style) = self.ResolveStyleString(value) {
            self.state.borrow_mut().CurrentMut().stroke_style = style;
        }
    }
    pub fn setFillStyleString(&self, value: &str) {
        if let Some(style) = self.ResolveStyleString(value) {
            self.state.borrow_mut().CurrentMut().fill_style = style;
        }
    }
    /// setStrokeStyle / setFillStyle with a CanvasGradient or CanvasPattern
    /// (a pattern from a tainted source taints the canvas).
    pub fn setStrokeStyle(&self, style: CanvasStyle) {
        if matches!(&style, CanvasStyle::Pattern(pattern) if !pattern.OriginClean()) {
            self.SetOriginTainted();
        }
        self.state.borrow_mut().CurrentMut().stroke_style = style;
    }
    pub fn setFillStyle(&self, style: CanvasStyle) {
        if matches!(&style, CanvasStyle::Pattern(pattern) if !pattern.OriginClean()) {
            self.SetOriginTainted();
        }
        self.state.borrow_mut().CurrentMut().fill_style = style;
    }
    /// createLinearGradient (the binding rejects non-finite arguments).
    pub fn createLinearGradient(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Rc<CanvasGradient> {
        Rc::new(CanvasGradient::Linear(x0, y0, x1, y1))
    }
    /// createRadialGradient: a negative radius is an IndexSizeError.
    pub fn createRadialGradient(
        &self,
        x0: f64,
        y0: f64,
        r0: f64,
        x1: f64,
        y1: f64,
        r1: f64,
    ) -> Result<Rc<CanvasGradient>, CanvasException> {
        if r0 < 0.0 || r1 < 0.0 {
            return Err(CanvasException::IndexSizeError(format!(
                "The {} provided is less than 0.",
                if r0 < 0.0 { "r0" } else { "r1" }
            )));
        }
        Ok(Rc::new(CanvasGradient::Radial(x0, y0, r0, x1, y1, r1)))
    }
    /// createConicGradient.
    pub fn createConicGradient(&self, start_angle: f64, x: f64, y: f64) -> Rc<CanvasGradient> {
        Rc::new(CanvasGradient::Conic(start_angle, x, y))
    }
    /// createPattern over the source's current frame (the binding resolves
    /// the CanvasImageSource; a source that is not ready yields None there).
    pub fn createPattern(
        &self,
        image: Canvas2DImage,
        repetition: Option<&str>,
    ) -> Result<Rc<CanvasPattern>, CanvasException> {
        let repeat = CanvasPattern::ParseRepetitionType(repetition)?;
        Ok(Rc::new(CanvasPattern::new(image, repeat)))
    }

    // ---------------------------------------------------------------
    // CanvasPathDrawingStyles.

    pub fn lineWidth(&self) -> f64 {
        self.state.borrow().Current().line_width
    }
    pub fn setLineWidth(&self, width: f64) {
        if width.is_finite() && width > 0.0 {
            self.state.borrow_mut().CurrentMut().line_width = width;
        }
    }
    pub fn lineCap(&self) -> &'static str {
        self.state.borrow().Current().line_cap.Name()
    }
    pub fn setLineCap(&self, cap: &str) {
        if let Some(cap) = LineCap::Parse(cap) {
            self.state.borrow_mut().CurrentMut().line_cap = cap;
        }
    }
    pub fn lineJoin(&self) -> &'static str {
        self.state.borrow().Current().line_join.Name()
    }
    pub fn setLineJoin(&self, join: &str) {
        if let Some(join) = LineJoin::Parse(join) {
            self.state.borrow_mut().CurrentMut().line_join = join;
        }
    }
    pub fn miterLimit(&self) -> f64 {
        self.state.borrow().Current().miter_limit
    }
    pub fn setMiterLimit(&self, limit: f64) {
        if limit.is_finite() && limit > 0.0 {
            self.state.borrow_mut().CurrentMut().miter_limit = limit;
        }
    }
    /// setLineDash: a negative or non-finite entry ignores the call; an
    /// odd list is doubled (CanvasRenderingContext2DState::SetLineDash).
    pub fn setLineDash(&self, dash: &[f64]) {
        if dash.iter().any(|value| !value.is_finite() || *value < 0.0) {
            return;
        }
        let mut list = dash.to_vec();
        if dash.len() % 2 == 1 {
            list.extend_from_slice(dash);
        }
        self.state.borrow_mut().CurrentMut().line_dash = list;
    }
    pub fn getLineDash(&self) -> Vec<f64> {
        self.state.borrow().Current().line_dash.clone()
    }
    pub fn lineDashOffset(&self) -> f64 {
        self.state.borrow().Current().line_dash_offset
    }
    pub fn setLineDashOffset(&self, offset: f64) {
        if offset.is_finite() {
            self.state.borrow_mut().CurrentMut().line_dash_offset = offset;
        }
    }

    // ---------------------------------------------------------------
    // CanvasTextDrawingStyles.

    /// CanvasRenderingContext2D::font: the realized font's serialization.
    pub fn font(&self) -> String {
        self.state
            .borrow()
            .Current()
            .font
            .as_ref()
            .map_or_else(|| DEFAULT_CANVAS_FONT.to_string(), |font| font.serialized.clone())
    }
    /// CanvasRenderingContext2D::setFont: an invalid `font` value is ignored.
    pub fn setFont(&self, font: &str) {
        {
            let s = self.state.borrow();
            if s.Current().font.is_some() && s.Current().unparsed_font == font {
                return;
            }
        }
        let Some(resolved) = self.host.ResolveFont(font) else {
            return;
        };
        let mut s = self.state.borrow_mut();
        let state = s.CurrentMut();
        state.font = Some(Arc::new(resolved));
        state.unparsed_font = font.into();
    }
    /// AccessFont: the realized font, realizing the default on first use.
    fn AccessFont(&self) -> Option<Arc<Canvas2DFont>> {
        if let Some(font) = self.state.borrow().Current().font.clone() {
            return Some(font);
        }
        let font = Arc::new(self.host.ResolveFont(DEFAULT_CANVAS_FONT)?);
        let mut s = self.state.borrow_mut();
        let state = s.CurrentMut();
        state.font = Some(font.clone());
        state.unparsed_font = DEFAULT_CANVAS_FONT.into();
        Some(font)
    }
    pub fn textAlign(&self) -> &'static str {
        self.state.borrow().Current().text_align.Name()
    }
    pub fn setTextAlign(&self, align: &str) {
        if let Some(align) = TextAlign::Parse(align) {
            self.state.borrow_mut().CurrentMut().text_align = align;
        }
    }
    pub fn textBaseline(&self) -> &'static str {
        self.state.borrow().Current().text_baseline.Name()
    }
    pub fn setTextBaseline(&self, baseline: &str) {
        if let Some(baseline) = TextBaseline::Parse(baseline) {
            self.state.borrow_mut().CurrentMut().text_baseline = baseline;
        }
    }
    pub fn direction(&self) -> &'static str {
        self.state.borrow().Current().direction.Name()
    }
    pub fn setDirection(&self, direction: &str) {
        if let Some(direction) = CanvasDirection::Parse(direction) {
            self.state.borrow_mut().CurrentMut().direction = direction;
        }
    }

    // ---------------------------------------------------------------
    // CanvasPath (the context's current default path) and CanvasDrawPath.

    /// Run a CanvasPath operation on the current default path.
    pub fn WithPath<R>(&self, operation: impl FnOnce(&mut CanvasPath) -> R) -> R {
        let mut s = self.state.borrow_mut();
        operation(&mut s.path)
    }

    /// beginPath.
    pub fn beginPath(&self) {
        self.state.borrow_mut().path.Clear();
    }

    /// GetFlags (canvas_rendering_context_2d_state.cc).
    fn Flags(
        state: &CanvasRenderingContext2DState,
        paint_type: PaintType,
        shadow_mode: Canvas2DShadowMode,
    ) -> Canvas2DPaint {
        let style = |style: &CanvasStyle| match style {
            CanvasStyle::Color(color) => Canvas2DShader::Color(*color),
            CanvasStyle::Gradient(gradient) => Canvas2DShader::Gradient(gradient.Shader()),
            CanvasStyle::Pattern(pattern) => Canvas2DShader::Pattern(Arc::new(pattern.Shader())),
        };
        let (paint_style, shader) = match paint_type {
            PaintType::Fill => (Canvas2DPaintStyle::Fill, Some(style(&state.fill_style))),
            PaintType::Stroke => (Canvas2DPaintStyle::Stroke, Some(style(&state.stroke_style))),
            PaintType::Image => (Canvas2DPaintStyle::Fill, None),
        };
        let stroke = (paint_type == PaintType::Stroke).then(|| Canvas2DStroke {
            width: state.line_width as f32,
            cap: state.line_cap,
            join: state.line_join,
            miter_limit: state.miter_limit as f32,
            dash: state.line_dash.iter().map(|v| *v as f32).collect(),
            dash_offset: state.line_dash_offset as f32,
        });
        let draws_shadows = state.ShouldDrawShadows();
        let (shadow, shadow_mode) = match shadow_mode {
            Canvas2DShadowMode::ForegroundOnly => (None, Canvas2DShadowMode::ForegroundOnly),
            Canvas2DShadowMode::ShadowAndForeground if !draws_shadows => {
                (None, Canvas2DShadowMode::ForegroundOnly)
            }
            mode if !draws_shadows => (None, mode),
            mode => (
                Some(Canvas2DShadow {
                    offset_x: state.shadow_offset_x as f32,
                    offset_y: state.shadow_offset_y as f32,
                    blur_sigma: (state.shadow_blur * 0.5) as f32,
                    color: state.shadow_color,
                }),
                mode,
            ),
        };
        Canvas2DPaint {
            style: paint_style,
            shader,
            global_alpha: state.global_alpha as f32,
            blend_mode: state.global_composite,
            stroke,
            shadow,
            shadow_mode,
            anti_alias: true,
            image_smoothing: state
                .image_smoothing_enabled
                .then_some(state.image_smoothing_quality),
        }
    }

    /// BaseRenderingContext2D::Draw: choose the compositing path for the
    /// state's composite operation and record `record`'s op with the
    /// state's paint. Returns whether anything was recorded.
    fn Draw(&self, paint_type: PaintType, record: &dyn Fn(Canvas2DPaint) -> Canvas2DOp) -> bool {
        {
            let mut s = self.state.borrow_mut();
            if s.lost || s.width == 0 || s.height == 0 {
                return false;
            }
            let state = s.Current();
            let ctm = state.transform;
            if !ctm.IsInvertible() {
                return false;
            }
            let op = state.global_composite;
            let mut ops = Vec::new();
            if op.IsFullCanvasCompositeMode() || state.HasFilter() {
                // CompositedDraw (base_rendering_context_2d.h): the shadow and
                // the foreground each composite through their own pass.
                ops.push(Canvas2DOp::SetMatrix(AffineTransform::default()));
                if state.ShouldDrawShadows() {
                    let mut shadow = Self::Flags(state, paint_type, Canvas2DShadowMode::ShadowOnly);
                    shadow.blend_mode = op;
                    ops.push(Canvas2DOp::Save);
                    ops.push(Canvas2DOp::SetMatrix(ctm));
                    ops.push(record(shadow));
                    ops.push(Canvas2DOp::Restore);
                }
                ops.push(Canvas2DOp::SaveLayer { blend_mode: op });
                let mut foreground = Self::Flags(state, paint_type, Canvas2DShadowMode::ForegroundOnly);
                foreground.blend_mode = Canvas2DBlendMode::SrcOver;
                ops.push(Canvas2DOp::SetMatrix(ctm));
                ops.push(record(foreground));
                ops.push(Canvas2DOp::Restore);
                ops.push(Canvas2DOp::SetMatrix(ctm));
            } else if op == Canvas2DBlendMode::Src {
                // "copy": ClearCanvas, then the foreground alone.
                ops.push(Canvas2DOp::Clear(if s.alpha {
                    CanvasColor::TRANSPARENT
                } else {
                    CanvasColor::BLACK
                }));
                ops.push(record(Self::Flags(state, paint_type, Canvas2DShadowMode::ForegroundOnly)));
            } else {
                ops.push(record(Self::Flags(
                    state,
                    paint_type,
                    Canvas2DShadowMode::ShadowAndForeground,
                )));
            }
            s.commands.extend(ops);
        }
        self.DidDraw();
        true
    }

    /// DrawPathInternal.
    fn DrawPathInternal(&self, path: &Path, paint_type: PaintType, rule: WindRule) {
        if path.IsEmpty() {
            return;
        }
        let bounds = path.GetSkPath().getBounds();
        if !(bounds.fLeft.is_finite()
            && bounds.fTop.is_finite()
            && bounds.fRight.is_finite()
            && bounds.fBottom.is_finite())
        {
            return;
        }
        let path = PathWithWindRule(path, rule);
        self.Draw(paint_type, &|paint| Canvas2DOp::DrawPath { path: path.clone(), paint });
    }

    fn CurrentPath(&self) -> Path {
        self.state.borrow().path.GetPath()
    }

    /// fill(optional CanvasFillRule winding = "nonzero").
    pub fn fill(&self, winding: &str) {
        let path = self.CurrentPath();
        self.DrawPathInternal(&path, PaintType::Fill, ParseWinding(winding));
    }
    /// fill(Path2D path, optional CanvasFillRule winding).
    pub fn fillPath(&self, path: &Path, winding: &str) {
        self.DrawPathInternal(path, PaintType::Fill, ParseWinding(winding));
    }
    /// stroke().
    pub fn stroke(&self) {
        let path = self.CurrentPath();
        self.DrawPathInternal(&path, PaintType::Stroke, WindRule::RULE_NONZERO);
    }
    /// stroke(Path2D path).
    pub fn strokePath(&self, path: &Path) {
        self.DrawPathInternal(path, PaintType::Stroke, WindRule::RULE_NONZERO);
    }

    /// ClipInternal: the clip is recorded and kept (in device space) on the
    /// state for RestoreMatrixClipStack.
    fn ClipInternal(&self, path: &Path, winding: &str) {
        let mut s = self.state.borrow_mut();
        if s.lost {
            return;
        }
        let ctm = s.Current().transform;
        if !ctm.IsInvertible() {
            return;
        }
        let path = PathWithWindRule(path, ParseWinding(winding));
        let device = Path::FromSkPath(path.GetSkPath().makeTransform(&AffineTransformToSkMatrix(&ctm)));
        // Settings::GetAntialiasedClips2dCanvasEnabled defaults to true.
        let anti_alias = true;
        s.CurrentMut().clip_list.push(CanvasClip { path: device, anti_alias });
        s.commands.push(Canvas2DOp::ClipPath { path, anti_alias });
    }
    /// clip(optional CanvasFillRule winding).
    pub fn clip(&self, winding: &str) {
        let path = self.CurrentPath();
        self.ClipInternal(&path, winding);
    }
    /// clip(Path2D path, optional CanvasFillRule winding).
    pub fn clipPath(&self, path: &Path, winding: &str) {
        self.ClipInternal(path, winding);
    }

    /// IsPointInPathInternal.
    fn IsPointInPathInternal(&self, path: &Path, x: f64, y: f64, winding: &str) -> bool {
        let ctm = self.state.borrow().Current().transform;
        if !ctm.IsInvertible() || !x.is_finite() || !y.is_finite() {
            return false;
        }
        let point = ctm
            .Inverse()
            .MapPoint(&PointF::new(ClampToFloat(x), ClampToFloat(y)));
        let path = PathWithWindRule(path, ParseWinding(winding));
        path.GetSkPath()
            .contains(skia::src::core::SkPoint::SkPoint::make(point.x(), point.y()))
    }
    pub fn isPointInPath(&self, x: f64, y: f64, winding: &str) -> bool {
        let path = self.CurrentPath();
        self.IsPointInPathInternal(&path, x, y, winding)
    }
    pub fn isPointInPathWithPath(&self, path: &Path, x: f64, y: f64, winding: &str) -> bool {
        self.IsPointInPathInternal(path, x, y, winding)
    }

    /// IsPointInStrokeInternal: Path::StrokeContains with the state's
    /// StrokeData, stroked at the CTM's resolution.
    fn IsPointInStrokeInternal(&self, path: &Path, x: f64, y: f64) -> bool {
        use skia::src::core::SkPaint::{Cap, Join, SkPaint, Style};
        let (ctm, width, cap, join, miter, dash, dash_offset) = {
            let s = self.state.borrow();
            let state = s.Current();
            (
                state.transform,
                state.line_width,
                state.line_cap,
                state.line_join,
                state.miter_limit,
                state.line_dash.clone(),
                state.line_dash_offset,
            )
        };
        if !ctm.IsInvertible() || !x.is_finite() || !y.is_finite() {
            return false;
        }
        let point = ctm
            .Inverse()
            .MapPoint(&PointF::new(ClampToFloat(x), ClampToFloat(y)));
        let mut paint = SkPaint::default();
        paint.setStyle(Style::kStroke_Style);
        paint.setStrokeWidth(width as f32);
        paint.setStrokeCap(match cap {
            LineCap::Butt => Cap::kButt_Cap,
            LineCap::Round => Cap::kRound_Cap,
            LineCap::Square => Cap::kSquare_Cap,
        });
        paint.setStrokeJoin(match join {
            LineJoin::Miter => Join::kMiter_Join,
            LineJoin::Round => Join::kRound_Join,
            LineJoin::Bevel => Join::kBevel_Join,
        });
        paint.setStrokeMiter(miter as f32);
        if !dash.is_empty() && dash.iter().sum::<f64>() > 0.0 {
            let intervals: Vec<f32> = dash.iter().map(|v| *v as f32).collect();
            paint.setPathEffect(skia::src::effects::SkDashPathEffect::Make(
                &intervals,
                dash_offset as f32,
            ));
        }
        let mut builder = skia::src::core::SkPathBuilder::SkPathBuilder::new();
        skia::src::core::SkPathUtils::FillPathWithPaint(
            path.GetSkPath(),
            &paint,
            &mut builder,
            None,
            &AffineTransformToSkMatrix(&ctm),
        );
        let stroke = builder.detach(None);
        stroke.contains(skia::src::core::SkPoint::SkPoint::make(point.x(), point.y()))
    }
    pub fn isPointInStroke(&self, x: f64, y: f64) -> bool {
        let path = self.CurrentPath();
        self.IsPointInStrokeInternal(&path, x, y)
    }
    pub fn isPointInStrokeWithPath(&self, path: &Path, x: f64, y: f64) -> bool {
        self.IsPointInStrokeInternal(path, x, y)
    }

    // ---------------------------------------------------------------
    // CanvasRect.

    /// clearRect: a kClear rect, ignoring style, alpha, shadow and
    /// composite state.
    pub fn clearRect(&self, x: f64, y: f64, width: f64, height: f64) {
        if !ValidateRectForCanvas(x, y, width, height) {
            return;
        }
        {
            let mut s = self.state.borrow_mut();
            if s.lost || s.width == 0 || s.height == 0 || !s.Current().transform.IsInvertible() {
                return;
            }
            let (x, y, width, height) = NormalizeRect(x, y, width, height);
            s.commands.push(Canvas2DOp::DrawRect {
                rect: Rect(x, y, width, height),
                paint: Canvas2DPaint {
                    style: Canvas2DPaintStyle::Fill,
                    shader: Some(Canvas2DShader::Color(CanvasColor::BLACK)),
                    global_alpha: 1.0,
                    blend_mode: Canvas2DBlendMode::Clear,
                    stroke: None,
                    shadow: None,
                    shadow_mode: Canvas2DShadowMode::ForegroundOnly,
                    anti_alias: false,
                    image_smoothing: None,
                },
            });
        }
        self.DidDraw();
    }

    /// fillRect.
    pub fn fillRect(&self, x: f64, y: f64, width: f64, height: f64) {
        if !ValidateRectForCanvas(x, y, width, height) {
            return;
        }
        let (x, y, width, height) = NormalizeRect(x, y, width, height);
        let rect = Rect(x, y, width, height);
        self.Draw(PaintType::Fill, &|paint| Canvas2DOp::DrawRect { rect, paint });
    }

    /// strokeRect: a zero width or height strokes a line
    /// (StrokeRectOnCanvas).
    pub fn strokeRect(&self, x: f64, y: f64, width: f64, height: f64) {
        if !ValidateRectForCanvas(x, y, width, height) {
            return;
        }
        let (x, y, width, height) = NormalizeRect(x, y, width, height);
        if width == 0.0 || height == 0.0 {
            let mut builder = crate::path_builder::PathBuilder::new();
            builder.MoveTo(PointF::new(x, y));
            builder.LineTo(PointF::new(x + width, y + height));
            let path = builder.Finalize();
            self.Draw(PaintType::Stroke, &|paint| Canvas2DOp::DrawPath { path: path.clone(), paint });
            return;
        }
        let rect = Rect(x, y, width, height);
        self.Draw(PaintType::Stroke, &|paint| Canvas2DOp::DrawRect { rect, paint });
    }

    // ---------------------------------------------------------------
    // CanvasDrawImage.

    /// drawImage(image, sx, sy, sw, sh, dx, dy, dw, dh) over the source's
    /// current frame. The binding resolves the overloads with the source's
    /// element size (a frame that is not ready draws nothing there).
    #[allow(clippy::too_many_arguments)]
    pub fn drawImage(
        &self,
        image: &Canvas2DImage,
        sx: f64,
        sy: f64,
        sw: f64,
        sh: f64,
        dx: f64,
        dy: f64,
        dw: f64,
        dh: f64,
    ) {
        if ![sx, sy, sw, sh, dx, dy, dw, dh].iter().all(|v| v.is_finite())
            || sw == 0.0
            || sh == 0.0
            || dw == 0.0
            || dh == 0.0
        {
            return;
        }
        let (sx, sy, sw, sh) = NormalizeRect(sx, sy, sw, sh);
        let (dx, dy, dw, dh) = NormalizeRect(dx, dy, dw, dh);
        let mut src = Rect(sx, sy, sw, sh);
        let mut dst = Rect(dx, dy, dw, dh);
        // ClipRectsToImageRect.
        let image_rect = Rect(0.0, 0.0, image.width as f32, image.height as f32);
        if !image_rect.Contains(&src) {
            let scale_x = dst.width() / src.width();
            let scale_y = dst.height() / src.height();
            let offset_x = dst.x() - src.x() * scale_x;
            let offset_y = dst.y() - src.y() * scale_y;
            src.Intersect(image_rect);
            dst = src;
            dst.Scale(scale_x, scale_y);
            dst.Offset(offset_x, offset_y);
        }
        if src.IsEmpty() {
            return;
        }
        let origin_clean = image.origin_clean;
        let image = image.clone();
        self.Draw(PaintType::Image, &|paint| Canvas2DOp::DrawImageRect {
            image: image.clone(),
            src,
            dst,
            paint,
        });
        if !origin_clean {
            self.SetOriginTainted();
        }
    }

    // ---------------------------------------------------------------
    // CanvasText.

    /// The text direction for drawing (ToTextDirection).
    fn TextDirection(&self) -> TextDirection {
        match self.state.borrow().Current().direction {
            CanvasDirection::Ltr => TextDirection::kLtr,
            CanvasDirection::Rtl => TextDirection::kRtl,
            CanvasDirection::Inherit => self.host.InheritedDirection(),
        }
    }

    /// TextRun::SetNormalizeSpace: the HTML "replace all ASCII whitespace
    /// with U+0020" step of the text preparation algorithm.
    fn NormalizeSpace(text: &str) -> Vec<u16> {
        text.encode_utf16()
            .map(|c| if matches!(c, 0x09 | 0x0A | 0x0C | 0x0D) { 0x20 } else { c })
            .collect()
    }

    /// The x offset textAlign applies for `width` in `direction`.
    fn TextAlignOffset(align: TextAlign, direction: TextDirection, width: f32) -> f32 {
        let rtl = direction == TextDirection::kRtl;
        let align = match align {
            TextAlign::Start if rtl => TextAlign::Right,
            TextAlign::Start => TextAlign::Left,
            TextAlign::End if rtl => TextAlign::Left,
            TextAlign::End => TextAlign::Right,
            other => other,
        };
        match align {
            TextAlign::Center => width / 2.0,
            TextAlign::Right => width,
            _ => 0.0,
        }
    }

    /// CanvasRenderingContext2D::DrawTextInternal.
    fn DrawTextInternal(&self, text: &str, x: f64, y: f64, paint_type: PaintType, max_width: Option<f64>) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        if let Some(max_width) = max_width {
            if !max_width.is_finite() || max_width <= 0.0 {
                return;
            }
        }
        let Some(font) = self.AccessFont() else {
            return;
        };
        let direction = self.TextDirection();
        let normalized = Self::NormalizeSpace(text);
        let Some(shaped) = self.host.ShapeText(&font, &normalized, direction) else {
            return;
        };
        let (align, baseline) = {
            let s = self.state.borrow();
            (s.Current().text_align, s.Current().text_baseline)
        };
        let font_width = shaped.paint.width;
        let use_max_width = max_width.is_some_and(|max| max < f64::from(font_width));
        let width = if use_max_width {
            max_width.unwrap_or_default() as f32
        } else {
            font_width
        };
        let origin = PointF::new(
            ClampToFloat(x) - Self::TextAlignOffset(align, direction, width),
            ClampToFloat(y + f64::from(GetFontBaseline(baseline, shaped.ascent, shaped.descent))),
        );
        // "We draw when fontWidth is 0 so compositing operations (eg, a
        // "copy" op) still work."
        let scale_x = use_max_width.then(|| if font_width > 0.0 { width / font_width } else { 0.0 });
        let text = shaped.paint;
        self.Draw(paint_type, &|paint| Canvas2DOp::DrawText {
            origin,
            scale_x,
            text: text.clone(),
            paint,
        });
    }
    pub fn fillText(&self, text: &str, x: f64, y: f64, max_width: Option<f64>) {
        self.DrawTextInternal(text, x, y, PaintType::Fill, max_width);
    }
    pub fn strokeText(&self, text: &str, x: f64, y: f64, max_width: Option<f64>) {
        self.DrawTextInternal(text, x, y, PaintType::Stroke, max_width);
    }
    /// CanvasRenderingContext2D::measureText.
    pub fn measureText(&self, text: &str) -> TextMetrics {
        let Some(font) = self.AccessFont() else {
            return TextMetrics::default();
        };
        let direction = self.TextDirection();
        let normalized = Self::NormalizeSpace(text);
        let Some(shaped) = self.host.ShapeText(&font, &normalized, direction) else {
            return TextMetrics::default();
        };
        let (align, baseline) = {
            let s = self.state.borrow();
            (s.Current().text_align, s.Current().text_baseline)
        };
        let width = shaped.paint.width;
        TextMetrics::Update(
            Canvas2DTextExtent {
                width,
                ascent: shaped.ascent,
                descent: shaped.descent,
            },
            baseline,
            Self::TextAlignOffset(align, direction, width),
        )
    }

    // ---------------------------------------------------------------
    // CanvasImageData.

    /// createImageData(sw, sh).
    pub fn createImageData(&self, sw: i32, sh: i32) -> Result<ImageDataBuffer, CanvasException> {
        if sw == 0 || sh == 0 {
            return Err(CanvasException::IndexSizeError(format!(
                "The source {} is 0.",
                if sw == 0 { "width" } else { "height" }
            )));
        }
        ImageDataBuffer::Create(sw.unsigned_abs(), sh.unsigned_abs())
    }

    /// getImageData(sx, sy, sw, sh).
    pub fn getImageData(&self, sx: i32, sy: i32, sw: i32, sh: i32) -> Result<ImageDataBuffer, CanvasException> {
        if sw == 0 || sh == 0 {
            return Err(CanvasException::IndexSizeError(format!(
                "The source {} is 0.",
                if sw == 0 { "width" } else { "height" }
            )));
        }
        if !self.OriginClean() {
            return Err(CanvasException::SecurityError(
                "The canvas has been tainted by cross-origin data.".into(),
            ));
        }
        let (mut sx, mut sy) = (i64::from(sx), i64::from(sy));
        let (mut sw, mut sh) = (i64::from(sw), i64::from(sh));
        if sw < 0 {
            sx += sw;
            sw = -sw;
        }
        if sh < 0 {
            sy += sh;
            sh = -sh;
        }
        if sx + sw > i64::from(i32::MAX) || sy + sh > i64::from(i32::MAX) || sx < i64::from(i32::MIN) || sy < i64::from(i32::MIN) {
            return Err(CanvasException::RangeError("Out of memory at ImageData creation".into()));
        }
        let mut image_data = ImageDataBuffer::Create(sw as u32, sh as u32)?;
        let mut s = self.state.borrow_mut();
        if s.lost || s.width == 0 || s.height == 0 {
            return Ok(image_data);
        }
        let _ = s.Flush();
        if let Some(pixels) = s.backend.ReadPixels(sx as i32, sy as i32, sw as u32, sh as u32) {
            if pixels.len() == image_data.data.len() {
                image_data.data = pixels;
            }
        }
        Ok(image_data)
    }

    /// putImageData(data, dx, dy[, dirtyX, dirtyY, dirtyWidth, dirtyHeight]).
    pub fn putImageData(
        &self,
        data: &ImageDataBuffer,
        dx: i32,
        dy: i32,
        dirty: Option<[i32; 4]>,
    ) -> Result<(), CanvasException> {
        if data.data.len() < data.width as usize * data.height as usize * 4 {
            return Err(CanvasException::InvalidStateError(
                "The source data has been detached.".into(),
            ));
        }
        let [mut dirty_x, mut dirty_y, mut dirty_width, mut dirty_height] =
            dirty.unwrap_or([0, 0, data.width as i32, data.height as i32]);
        if dirty_width < 0 {
            dirty_x = dirty_x.saturating_add(dirty_width);
            dirty_width = dirty_width.saturating_neg();
        }
        if dirty_height < 0 {
            dirty_y = dirty_y.saturating_add(dirty_height);
            dirty_height = dirty_height.saturating_neg();
        }
        let intersect = |a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)| {
            let left = a.0.max(b.0);
            let top = a.1.max(b.1);
            let right = (a.0 + a.2).min(b.0 + b.2);
            let bottom = (a.1 + a.3).min(b.1 + b.3);
            (left, top, (right - left).max(0), (bottom - top).max(0))
        };
        let (canvas_width, canvas_height) = self.CanvasSizeU32();
        let mut dest = intersect(
            (i64::from(dirty_x), i64::from(dirty_y), i64::from(dirty_width), i64::from(dirty_height)),
            (0, 0, i64::from(data.width), i64::from(data.height)),
        );
        dest.0 += i64::from(dx);
        dest.1 += i64::from(dy);
        let dest = intersect(dest, (0, 0, i64::from(canvas_width), i64::from(canvas_height)));
        if dest.2 <= 0 || dest.3 <= 0 {
            return Ok(());
        }
        let source_x = (dest.0 - i64::from(dx)) as usize;
        let source_y = (dest.1 - i64::from(dy)) as usize;
        let (width, height) = (dest.2 as usize, dest.3 as usize);
        let mut pixels = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            let start = ((source_y + row) * data.width as usize + source_x) * 4;
            pixels.extend_from_slice(&data.data[start..start + width * 4]);
        }
        {
            let mut s = self.state.borrow_mut();
            if s.lost {
                return Ok(());
            }
            let _ = s.Flush();
            if s
                .backend
                .WritePixels(dest.0 as i32, dest.1 as i32, width as u32, height as u32, &pixels)
                .is_err()
            {
                s.lost = true;
                return Ok(());
            }
            // The write landed in the resource itself: the content changed
            // without a recorded draw.
            s.snapshot = None;
            s.revision = s.revision.checked_add(1).expect("canvas content revision overflow");
        }
        self.host.DidDraw();
        Ok(())
    }

    // ---------------------------------------------------------------
    // drawElementImage.

    pub fn DrawElementImage(
        &self,
        source: DrawElementImageSource<'_, CanvasRecord>,
        arguments: DrawElementImageArguments,
    ) -> Result<Option<gfx::Transform>, DrawElementImageError> {
        DrawElementImage(self, source, arguments)
    }
}

impl DrawElementImageContext for CanvasRenderingContext2D {
    type Record = CanvasRecord;
    fn CanvasDrawElementEnabled(&self) -> bool {
        self.host.CanvasDrawElementEnabled()
    }
    fn ElementCanvasTransformEnabled(&self) -> bool {
        self.host.ElementCanvasTransformEnabled()
    }
    fn GetOrCreatePaintCanvas(&self) -> bool {
        !self.state.borrow().lost
    }
    fn HasDocumentView(&self) -> bool {
        self.host.HasDocumentView()
    }
    fn GeometryHost(&self) -> Option<&dyn DrawElementImageGeometryHost> {
        Some(self.host.as_ref())
    }
    fn GetChildPaintRecord(
        &self,
        element: CanvasElementIdentity,
    ) -> Option<PublishedCanvasChildRecord> {
        self.host.GetChildPaintRecord(element)
    }
    fn CanvasSize(&self) -> [i32; 2] {
        let s = self.state.borrow();
        [s.width as i32, s.height as i32]
    }
    // Source canvas_rendering_context_2d_state.cc:565-568 returns the
    // state's resolved filter immediately for the admitted kNone state.
    fn ResolveFilter(&self) -> ResolvedElementImageFilter {
        self.state.borrow().Current().resolved_filter
    }
    fn CurrentTransform(&self) -> gfx::Transform {
        self.state.borrow().Current().transform.ToTransform()
    }
    fn DrawElementRecord(&self, draw: ElementImageDraw<CanvasRecord>) {
        {
            let mut s = self.state.borrow_mut();
            let current = s.Current();
            // Canvas2DRecorderContext::Draw, h:868-878. An empty device clip or
            // singular state rejects the draw, but DrawElementInternal still
            // computes/returns its geometry transform after this call.
            if !current.transform.IsInvertible() || s.width == 0 || s.height == 0 {
                return;
            }
            let transform = current.transform.ToTransform();
            let global_alpha = current.global_alpha as f32;
            s.commands.push(Canvas2DOp::DrawElementImage {
                transform,
                global_alpha,
                draw,
            });
        }
        self.DidDraw();
    }
}

struct Canvas2DContextOwner(CanvasRenderingContext2D);
impl CanvasRenderingContext for Canvas2DContextOwner {
    fn GetContextType(&self) -> CanvasContextType {
        CanvasContextType::Canvas2D
    }
    fn CreationAttributes(&self) -> CanvasContextCreationAttributesCore {
        self.0.creation_attributes
    }
    /// HTMLCanvasElement::Reset -> the context's Reset: a resized canvas
    /// starts over with the default state, an empty path and a cleared
    /// resource.
    fn Reshape(&mut self, width: u32, height: u32) {
        let mut s = self.0.state.borrow_mut();
        s.width = width;
        s.height = height;
        s.commands.clear();
        s.has_pending_draws = false;
        s.states = vec![CanvasRenderingContext2DState::default()];
        s.path = CanvasPath::new();
        s.origin_clean = true;
        s.snapshot = None;
        s.lost = s.backend.Reshape(width, height).is_err();
        s.RestoreMatrixClipStack();
        s.revision = s
            .revision
            .checked_add(1)
            .expect("canvas content revision overflow");
    }
    fn IsContextLost(&self) -> bool {
        self.0.state.borrow().lost
    }
    fn ContentRevision(&self) -> u64 {
        self.0.state.borrow().revision
    }
    fn OriginClean(&self) -> bool {
        self.0.OriginClean()
    }
    fn PaintRenderingResultsToCanvas(&mut self) -> Option<CanvasPixelSnapshot> {
        let mut s = self.0.state.borrow_mut();
        s.Flush().ok()?;
        s.backend.Snapshot()
    }
    fn AsCanvasRenderingContext2D(&self) -> Option<&CanvasRenderingContext2D> {
        Some(&self.0)
    }
    fn GetImage(&mut self) -> Option<Canvas2DImage> {
        self.0.SnapshotImage()
    }
    fn TransferToImageBitmap(&mut self) -> Option<Canvas2DImage> {
        self.0.TransferToImageBitmap()
    }
}
pub struct Canvas2DContextFactory {
    host: Rc<dyn Canvas2DHost>,
    backend: Rc<dyn Canvas2DBackendFactory>,
    created: Option<CanvasRenderingContext2D>,
}
impl Canvas2DContextFactory {
    pub fn new(host: Rc<dyn Canvas2DHost>, backend: Rc<dyn Canvas2DBackendFactory>) -> Self {
        Self {
            host,
            backend,
            created: None,
        }
    }
    pub fn TakeCreated(&mut self) -> Option<CanvasRenderingContext2D> {
        self.created.take()
    }
}
impl CanvasContextFactory for Canvas2DContextFactory {
    fn Create(
        &mut self,
        kind: CanvasContextType,
        mut attributes: CanvasContextCreationAttributesCore,
        width: u32,
        height: u32,
    ) -> Option<Box<dyn CanvasRenderingContext>> {
        if kind != CanvasContextType::Canvas2D
            || width > i32::MAX as u32
            || height > i32::MAX as u32
        {
            return None;
        }
        let backend = self.backend.Create(width, height, attributes.alpha)?;
        // This recorder publishes immutable CPU snapshots. There is no
        // low-latency surface/layer capability on Canvas2DBackend yet; keep
        // the requested value but reject the effective desynchronized mode.
        // Source canvas_context_creation_attributes_core.h:34-39 explicitly
        // permits platform admission to disable the effective attribute.
        attributes.desynchronized &= backend.SupportsLowLatencyPresentation();
        let mut state = State {
            width,
            height,
            alpha: attributes.alpha,
            revision: 0,
            lost: false,
            backend,
            states: vec![CanvasRenderingContext2DState::default()],
            path: CanvasPath::new(),
            commands: Vec::new(),
            has_pending_draws: false,
            origin_clean: true,
            snapshot: None,
        };
        state.RestoreMatrixClipStack();
        let context = CanvasRenderingContext2D {
            state: Rc::new(RefCell::new(state)),
            host: self.host.clone(),
            creation_attributes: attributes,
        };
        self.created = Some(context.clone());
        Some(Box::new(Canvas2DContextOwner(context)))
    }
}
