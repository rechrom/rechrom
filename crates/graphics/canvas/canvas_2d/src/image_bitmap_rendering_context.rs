//! ImageBitmapRenderingContext, Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! modules/canvas/imagebitmap/image_bitmap_rendering_context.cc and
//! image_bitmap_rendering_context_base.cc (transferFromImageBitmap,
//! SetImage, GetImage, TransferToImageBitmap, Reset).
//!
//! The context's output bitmap is the transferred ImageBitmap's frame
//! (ImageLayerBridge's image); with none it is transparent black of the
//! canvas size. The script handle and the canvas's context share one owner,
//! as the 2D context's do.
#![allow(non_snake_case)]

use std::cell::RefCell;
use std::rc::Rc;

use crate::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha};
use crate::image_bitmap::{ImageBitmap, MakeBlankImage};
use crate::{
    CanvasContextCreationAttributesCore, CanvasContextFactory, CanvasContextType, CanvasException,
    CanvasPixelSnapshot, CanvasRenderingContext,
};

struct State {
    width: u32,
    height: u32,
    /// ImageLayerBridge's image: the transferred frame, or none.
    image: Option<Canvas2DImage>,
    revision: u64,
    /// HTMLCanvasElement::DidDraw / OffscreenCanvas::DidDraw: the canvas's
    /// paint is invalid (set by the binding that owns the canvas).
    did_draw: Option<Rc<dyn Fn()>>,
}

impl State {
    fn Changed(&mut self) {
        self.revision = self
            .revision
            .checked_add(1)
            .expect("bitmaprenderer content revision overflow");
    }
}

/// ImageBitmapRenderingContext (the script object and the canvas's
/// context share this owner).
#[derive(Clone)]
pub struct ImageBitmapRenderingContext {
    state: Rc<RefCell<State>>,
    attributes: CanvasContextCreationAttributesCore,
}

impl ImageBitmapRenderingContext {
    pub fn new(attributes: CanvasContextCreationAttributesCore, width: u32, height: u32) -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                width,
                height,
                image: None,
                revision: 0,
                did_draw: None,
            })),
            attributes,
        }
    }

    /// The wrapper identity of this context (its owner's address).
    pub fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.state) as *const () as usize
    }

    /// The canvas's DidDraw notification (its paint resource changed).
    pub fn SetDidDraw(&self, did_draw: Rc<dyn Fn()>) {
        self.state.borrow_mut().did_draw = Some(did_draw);
    }

    fn DidDraw(&self) {
        let did_draw = self.state.borrow().did_draw.clone();
        if let Some(did_draw) = did_draw {
            did_draw();
        }
    }

    /// The accepted creation attributes.
    pub fn CreationAttributes(&self) -> CanvasContextCreationAttributesCore {
        self.attributes
    }

    /// ImageBitmapRenderingContext::transferFromImageBitmap
    /// (image_bitmap_rendering_context.cc): null resets the output bitmap
    /// to transparent black; a detached bitmap is an InvalidStateError;
    /// otherwise the bitmap's frame moves into the context
    /// (ImageBitmapRenderingContextBase::SetImage over ImageBitmap::
    /// Transfer) and the bitmap is detached.
    pub fn transferFromImageBitmap(&self, bitmap: Option<&ImageBitmap>) -> Result<(), CanvasException> {
        let image = match bitmap {
            None => None,
            Some(bitmap) => {
                if bitmap.IsNeutered() {
                    return Err(CanvasException::InvalidStateError(
                        "The input ImageBitmap has been detached".into(),
                    ));
                }
                bitmap.Transfer()
            }
        };
        {
            let mut state = self.state.borrow_mut();
            state.image = image;
            state.Changed();
        }
        self.DidDraw();
        Ok(())
    }

    /// The output bitmap's origin-clean flag.
    pub fn OriginClean(&self) -> bool {
        self.state
            .borrow()
            .image
            .as_ref()
            .is_none_or(|image| image.origin_clean)
    }

    /// ImageBitmapRenderingContextBase::GetImage: the transferred frame;
    /// transparent black of the canvas size without one (the canvas's
    /// CreateTransparentImage). None for a zero-sized canvas.
    pub fn GetImage(&self) -> Option<Canvas2DImage> {
        let state = self.state.borrow();
        match &state.image {
            Some(image) => Some(image.clone()),
            None => MakeBlankImage(state.width, state.height),
        }
    }

    /// ImageBitmapRenderingContextBase::TransferToImageBitmap: the output
    /// bitmap leaves the context, which is transparent black again.
    pub fn TransferToImageBitmap(&self) -> Option<Canvas2DImage> {
        let image = self.GetImage()?;
        {
            let mut state = self.state.borrow_mut();
            state.image = None;
            state.Changed();
        }
        self.DidDraw();
        Some(image)
    }

    fn ContentRevision(&self) -> u64 {
        self.state.borrow().revision
    }

    /// ImageBitmapRenderingContextBase::Reset (a resized canvas): the
    /// output bitmap is cleared.
    fn Reset(&self, width: u32, height: u32) {
        let mut state = self.state.borrow_mut();
        state.width = width;
        state.height = height;
        state.image = None;
        state.Changed();
    }
}

/// The canvas-side owner of an ImageBitmapRenderingContext.
struct ImageBitmapContextOwner(ImageBitmapRenderingContext);

impl CanvasRenderingContext for ImageBitmapContextOwner {
    fn GetContextType(&self) -> CanvasContextType {
        CanvasContextType::BitmapRenderer
    }
    fn CreationAttributes(&self) -> CanvasContextCreationAttributesCore {
        self.0.attributes
    }
    fn Reshape(&mut self, width: u32, height: u32) {
        self.0.Reset(width, height);
    }
    fn IsContextLost(&self) -> bool {
        false
    }
    fn ContentRevision(&self) -> u64 {
        self.0.ContentRevision()
    }
    fn OriginClean(&self) -> bool {
        self.0.OriginClean()
    }
    /// The output bitmap as a premultiplied snapshot (its own size: the
    /// canvas draws it scaled into its box).
    fn PaintRenderingResultsToCanvas(&mut self) -> Option<CanvasPixelSnapshot> {
        let image = self.0.GetImage()?;
        let pixels = match image.alpha {
            Canvas2DImageAlpha::Premultiplied => (*image.pixels).clone(),
            Canvas2DImageAlpha::Unpremultiplied => image
                .pixels
                .chunks_exact(4)
                .flat_map(|p| {
                    let a = p[3] as u32;
                    let premultiply = |c: u8| {
                        let product = c as u32 * a + 128;
                        ((product + (product >> 8)) >> 8) as u8
                    };
                    [premultiply(p[0]), premultiply(p[1]), premultiply(p[2]), p[3]]
                })
                .collect(),
        };
        Some(CanvasPixelSnapshot {
            width: image.width,
            height: image.height,
            row_bytes: image.width as usize * 4,
            pixels,
        })
    }
    fn GetImage(&mut self) -> Option<Canvas2DImage> {
        self.0.GetImage()
    }
    fn TransferToImageBitmap(&mut self) -> Option<Canvas2DImage> {
        self.0.TransferToImageBitmap()
    }
    fn AsImageBitmapRenderingContext(&self) -> Option<&ImageBitmapRenderingContext> {
        Some(&self.0)
    }
}

/// ImageBitmapRenderingContext::Factory (the "bitmaprenderer" factory
/// modules/canvas registers for HTMLCanvasElement and OffscreenCanvas).
#[derive(Default)]
pub struct ImageBitmapRenderingContextFactory {
    created: Option<ImageBitmapRenderingContext>,
}

impl ImageBitmapRenderingContextFactory {
    pub fn TakeCreated(&mut self) -> Option<ImageBitmapRenderingContext> {
        self.created.take()
    }
}

impl CanvasContextFactory for ImageBitmapRenderingContextFactory {
    fn Create(
        &mut self,
        kind: CanvasContextType,
        attributes: CanvasContextCreationAttributesCore,
        width: u32,
        height: u32,
    ) -> Option<Box<dyn CanvasRenderingContext>> {
        if kind != CanvasContextType::BitmapRenderer {
            return None;
        }
        let context = ImageBitmapRenderingContext::new(attributes, width, height);
        self.created = Some(context.clone());
        Some(Box::new(ImageBitmapContextOwner(context)))
    }
}
