//! OffscreenCanvas, Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/offscreencanvas/offscreen_canvas.cc (SetSize :262-292,
//! transferToImageBitmap :301-335, GetSourceImageForCanvas :337-368,
//! convertToBlob's checks :427-486, GetCanvasRenderingContext :526-569,
//! OriginClean :592-594, PushFrameIfNeeded / PushFrame :694-735) and the
//! placeholder half of platform/graphics/offscreen_canvas_placeholder.cc.
//!
//! The OffscreenCanvas owns its rendering context (2D or bitmaprenderer;
//! the contexts come from the same factories HTMLCanvasElement uses). An
//! OffscreenCanvas created by HTMLCanvasElement.transferControlToOffscreen
//! names its placeholder canvas: the placeholder element shows the frames
//! this canvas pushes. Rechrom runs such canvases on the placeholder's
//! (main) thread only; the placeholder takes the pushed frame at the
//! rendering opportunity (CanvasResourceDispatcher's BeginFrame ->
//! PushFrameIfNeeded -> OffscreenCanvasPlaceholder::SetOffscreenCanvasResource).
#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::canvas_pattern::Canvas2DImage;
use crate::image_bitmap_rendering_context::ImageBitmapRenderingContext;
use crate::{
    CanvasContextCreationAttributesCore, CanvasContextFactory, CanvasContextType, CanvasException,
    CanvasRenderingContext,
};

/// The frame an OffscreenCanvas pushed to its placeholder
/// (OffscreenCanvasPlaceholder's placeholder_frame_ and its resource id).
#[derive(Clone)]
pub struct OffscreenCanvasFrame {
    pub image: Canvas2DImage,
    /// Increments with every pushed frame.
    pub revision: u64,
}

/// OffscreenCanvas::GetSourceImageForCanvas's outcome.
pub enum OffscreenCanvasSourceImage {
    /// kNormalSourceImageStatus with the context's current frame.
    Image(Canvas2DImage),
    /// kInvalidSourceImageStatus: no context (Blink still hands out a
    /// transparent frame of the canvas size, which createPattern uses).
    NoContext,
    /// kZeroSizeCanvasSourceImageStatus.
    ZeroSize,
}

/// OffscreenCanvas (offscreen_canvas.h).
pub struct OffscreenCanvas {
    width: Cell<u32>,
    height: Cell<u32>,
    context: RefCell<Option<Box<dyn CanvasRenderingContext>>>,
    is_neutered: Cell<bool>,
    origin_clean: Cell<bool>,
    /// placeholder_canvas_id_: the DOM node id of the placeholder
    /// HTMLCanvasElement, for a canvas made by transferControlToOffscreen.
    placeholder_canvas_id: Option<u64>,
    /// The context revision of the last pushed frame (needs_push_frame_ is
    /// a revision change).
    pushed_revision: Cell<Option<u64>>,
    /// The last pushed frame.
    placeholder_frame: RefCell<Option<OffscreenCanvasFrame>>,
    frame_counter: Cell<u64>,
}

impl OffscreenCanvas {
    /// OffscreenCanvas::Create (:181-191).
    pub fn new(width: u32, height: u32, placeholder_canvas_id: Option<u64>) -> Rc<Self> {
        Rc::new(Self {
            width: Cell::new(width.min(i32::MAX as u32)),
            height: Cell::new(height.min(i32::MAX as u32)),
            context: RefCell::new(None),
            is_neutered: Cell::new(false),
            origin_clean: Cell::new(true),
            placeholder_canvas_id,
            pushed_revision: Cell::new(None),
            placeholder_frame: RefCell::new(None),
            frame_counter: Cell::new(0),
        })
    }

    pub fn Width(&self) -> u32 {
        self.width.get()
    }
    pub fn Height(&self) -> u32 {
        self.height.get()
    }
    /// OffscreenCanvas::HasPlaceholderCanvas / PlaceholderCanvasId.
    pub fn PlaceholderCanvasId(&self) -> Option<u64> {
        self.placeholder_canvas_id
    }
    /// OffscreenCanvas::IsNeutered (a transferred canvas).
    pub fn IsNeutered(&self) -> bool {
        self.is_neutered.get()
    }
    /// OffscreenCanvas::SetNeutered (offscreen_canvas.cc): a canvas
    /// transferred away (it has no context) is neutered and its size is 0.
    pub fn SetNeutered(&self) {
        debug_assert!(self.context.borrow().is_none());
        self.is_neutered.set(true);
        self.width.set(0);
        self.height.set(0);
    }

    /// OffscreenCanvas::setWidth / setHeight -> SetSize (:250-292): a new
    /// size resets a 2D or bitmaprenderer context (and the origin-clean
    /// flag of a 2D canvas); setting the same size resets a 2D context.
    pub fn SetSize(&self, width: u32, height: u32) {
        let (width, height) = (width.min(i32::MAX as u32), height.min(i32::MAX as u32));
        let mut context = self.context.borrow_mut();
        let is_2d = context
            .as_ref()
            .is_some_and(|context| context.GetContextType() == CanvasContextType::Canvas2D);
        if (width, height) == (self.width.get(), self.height.get()) {
            if is_2d {
                if let Some(context) = context.as_mut() {
                    context.Reshape(width, height);
                }
                self.origin_clean.set(true);
            }
            return;
        }
        self.width.set(width);
        self.height.set(height);
        if let Some(context) = context.as_mut() {
            context.Reshape(width, height);
            if is_2d {
                self.origin_clean.set(true);
            }
        }
    }

    /// The type of the context, once one exists.
    pub fn ContextType(&self) -> Option<CanvasContextType> {
        self.context.borrow().as_ref().map(|context| context.GetContextType())
    }

    /// OffscreenCanvas::GetCanvasRenderingContext (:526-569): the existing
    /// context when it has `context_type` (else None: "OffscreenCanvas has
    /// an existing context of a different type"), or a new one from
    /// `factory`. Whether the canvas has a context of that type now.
    pub fn GetCanvasRenderingContext(
        &self,
        factory: &mut dyn CanvasContextFactory,
        context_type: CanvasContextType,
        attributes: CanvasContextCreationAttributesCore,
    ) -> bool {
        if let Some(existing) = self.ContextType() {
            return existing == context_type;
        }
        let created = factory.Create(context_type, attributes, self.width.get(), self.height.get());
        let has = created.is_some();
        *self.context.borrow_mut() = created;
        has
    }

    /// The 2D context, when the canvas has one.
    pub fn RenderingContext2D(&self) -> Option<crate::canvas_2d::CanvasRenderingContext2D> {
        self.context.borrow().as_ref()?.AsCanvasRenderingContext2D().cloned()
    }
    /// The bitmaprenderer context, when the canvas has one.
    pub fn BitmapRenderingContext(&self) -> Option<ImageBitmapRenderingContext> {
        self.context.borrow().as_ref()?.AsImageBitmapRenderingContext().cloned()
    }

    /// OffscreenCanvas::OriginClean (:592-594) with the context's taint.
    pub fn OriginClean(&self) -> bool {
        self.origin_clean.get()
            && self
                .context
                .borrow()
                .as_ref()
                .is_none_or(|context| context.OriginClean())
    }

    /// OffscreenCanvas::transferToImageBitmap (:301-335).
    pub fn TransferToImageBitmap(&self) -> Result<Canvas2DImage, CanvasException> {
        if self.is_neutered.get() {
            return Err(CanvasException::InvalidStateError(
                "Cannot transfer an ImageBitmap from a detached OffscreenCanvas".into(),
            ));
        }
        let origin_clean = self.OriginClean();
        let mut context = self.context.borrow_mut();
        let Some(context) = context.as_mut() else {
            return Err(CanvasException::InvalidStateError(
                "Cannot transfer an ImageBitmap from an OffscreenCanvas with no context".into(),
            ));
        };
        let mut image = context.TransferToImageBitmap().ok_or_else(|| {
            // Undocumented exception (not in spec).
            CanvasException::UnknownError("ImageBitmap construction failed".into())
        })?;
        image.origin_clean &= origin_clean;
        Ok(image)
    }

    /// OffscreenCanvas::GetSourceImageForCanvas (:337-368).
    pub fn GetSourceImageForCanvas(&self) -> OffscreenCanvasSourceImage {
        if self.context.borrow().is_none() {
            return OffscreenCanvasSourceImage::NoContext;
        }
        let (width, height) = (self.width.get(), self.height.get());
        if width == 0 || height == 0 {
            return OffscreenCanvasSourceImage::ZeroSize;
        }
        let origin_clean = self.OriginClean();
        let image = self
            .context
            .borrow_mut()
            .as_mut()
            .and_then(|context| context.GetImage())
            // CreateTransparentImage when the context has no frame.
            .or_else(|| crate::image_bitmap::MakeBlankImage(width, height));
        match image {
            Some(mut image) => {
                image.origin_clean &= origin_clean;
                OffscreenCanvasSourceImage::Image(image)
            }
            None => OffscreenCanvasSourceImage::ZeroSize,
        }
    }

    /// OffscreenCanvas::convertToBlob's checks and readback (:427-486): the
    /// frame to encode.
    pub fn ConvertToBlobImage(&self) -> Result<Canvas2DImage, CanvasException> {
        if self.is_neutered.get() {
            return Err(CanvasException::InvalidStateError(
                "OffscreenCanvas object is detached.".into(),
            ));
        }
        if !self.OriginClean() {
            return Err(CanvasException::SecurityError(
                "A tainted OffscreenCanvas may not be exported.".into(),
            ));
        }
        if self.width.get() == 0 || self.height.get() == 0 {
            return Err(CanvasException::IndexSizeError(
                "The size of the OffscreenCanvas is zero.".into(),
            ));
        }
        let mut context = self.context.borrow_mut();
        let Some(context) = context.as_mut() else {
            return Err(CanvasException::InvalidStateError(
                "The OffscreenCanvas has no rendering context.".into(),
            ));
        };
        context.GetImage().ok_or_else(|| {
            CanvasException::NotReadableError("Readback of the source image has failed.".into())
        })
    }

    /// OffscreenCanvas::PushFrameIfNeeded (:694-705) at the placeholder's
    /// rendering opportunity: a frame is pushed when the context drew since
    /// the last push (needs_push_frame_). Returns the placeholder's current
    /// frame.
    pub fn PushFrameIfNeeded(&self) -> Option<OffscreenCanvasFrame> {
        self.placeholder_canvas_id?;
        let (width, height) = (self.width.get(), self.height.get());
        let revision = self
            .context
            .borrow()
            .as_ref()
            .map(|context| context.ContentRevision());
        if let Some(revision) = revision {
            // PushFrame (:707-735): no frame for an empty canvas.
            if self.pushed_revision.get() != Some(revision) && width != 0 && height != 0 {
                self.pushed_revision.set(Some(revision));
                let origin_clean = self.OriginClean();
                let image = self
                    .context
                    .borrow_mut()
                    .as_mut()
                    .and_then(|context| context.GetImage());
                if let Some(mut image) = image {
                    image.origin_clean &= origin_clean;
                    let counter = self.frame_counter.get() + 1;
                    self.frame_counter.set(counter);
                    *self.placeholder_frame.borrow_mut() = Some(OffscreenCanvasFrame {
                        image,
                        revision: counter,
                    });
                }
            }
        }
        self.placeholder_frame.borrow().clone()
    }
}
