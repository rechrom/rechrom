//! DrawingRecorder's begin/end lifetime from Blink's
//! platform/graphics/paint/drawing_recorder.cc. Drawing commands are appended
//! to the recording's op buffer in the current chunk's local transform space;
//! closing a recorder appends one DrawingDisplayItem whose visual rect is the
//! ToEnclosingRect of the local rect. The client's `PaintSnapOffset` is zero
//! in the local recording space (Chromium's) and nonzero only while the paint
//! facade records its Flat shadow pass.
use std::cell::RefCell;

use crate::display_item_client::{DisplayItemClient, DisplayItemClientInfo};
use crate::display_item_id::{DisplayItemId, DisplayItemIdType};
use crate::graphics_context::GraphicsContextOwner;
use crate::PaintRect;

pub struct DrawingRecorder<'c, C: GraphicsContextOwner> {
    context: &'c RefCell<C>,
}

impl<'c, C: GraphicsContextOwner> DrawingRecorder<'c, C> {
    pub fn UseCachedDrawingIfPossible(
        context: &'c RefCell<C>,
        node: impl DisplayItemClient,
        item_type: DisplayItemIdType,
    ) -> bool {
        context
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.UseCachedDrawingIfPossible(node, item_type))
    }

    pub fn new(
        context: &'c RefCell<C>,
        node: impl DisplayItemClient,
        item_type: DisplayItemIdType,
        visual_rect: PaintRect,
    ) -> Self {
        context.borrow_mut().WithGraphicsContext(|graphics| {
            graphics.BeginDrawingRecorder(node, item_type, visual_rect)
        });
        Self { context }
    }

    pub fn with_client(
        context: &'c RefCell<C>,
        node: impl DisplayItemClient,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
        visual_rect: PaintRect,
    ) -> Self {
        context.borrow_mut().WithGraphicsContext(|graphics| {
            graphics.BeginDrawingRecorderWithClient(
                id,
                client,
                visual_rect,
                node.PaintSnapOffset(),
            )
        });
        Self { context }
    }

    // Source: platform/graphics/paint/drawing_recorder.h:76-79.
    pub fn UniteVisualRect(&self, rect: PaintRect) {
        self.context
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.UniteDrawingRecorderVisualRect(rect));
    }
}

impl<C: GraphicsContextOwner> Drop for DrawingRecorder<'_, C> {
    fn drop(&mut self) {
        self.context
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.EndDrawingRecorder());
    }
}
