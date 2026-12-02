//! Scoped PaintChunk property and identity replacement.
//!
//! Source entity: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/platform/graphics/paint/
//! scoped_paint_chunk_properties.h`.
//!
//! The scopes keyed by a painted object (its FragmentData's
//! LocalBorderBoxProperties, a PaintLayer client, a caret) are built in
//! core/paint (`paint_painter_base::paint_context`) and adopt the replaced
//! state through [`ScopedPaintChunkProperties::Adopt`].

use crate::display_item_client::DisplayItemClientInfo;
use crate::display_item_id::DisplayItemId;
use crate::graphics_context::GraphicsContextOwner;
use crate::paint_property_tree::{
    ClipPaintPropertyNode, EffectPaintPropertyNode, PropertyTreeState, TransformPaintPropertyNode,
};
use std::cell::RefCell;
use std::sync::Arc;

/// Translated scope behavior from Blink scoped_paint_chunk_properties.h.
/// Restoring properties deliberately does not restore the previous chunk ID.
pub struct ScopedPaintChunkProperties<'c, C: GraphicsContextOwner> {
    context: &'c RefCell<C>,
    /// The state the scope replaced, moved out of the chunker on entry and
    /// moved back on exit (scoped_paint_chunk_properties.h:68-75).
    previous: Option<PropertyTreeState>,
}

impl<'c, C: GraphicsContextOwner> ScopedPaintChunkProperties<'c, C> {
    /// A scope whose entry already replaced the chunk state with `previous`
    /// moved out (None: the state was unchanged, nothing to restore).
    pub fn Adopt(context: &'c RefCell<C>, previous: Option<PropertyTreeState>) -> Self {
        Self { context, previous }
    }

    pub fn state(context: &'c RefCell<C>, properties: PropertyTreeState) -> Self {
        let previous = context
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.replace_chunk_properties(properties));
        Self { context, previous: Some(previous) }
    }

    /// Source: `scoped_paint_chunk_properties.h:21-29`.
    pub fn with_client(
        context: &'c RefCell<C>,
        properties: PropertyTreeState,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
    ) -> Self {
        let previous = context.borrow_mut().WithGraphicsContext(|graphics| {
            graphics.replace_chunk_id_and_properties_raw(id, client, properties)
        });
        Self { context, previous: Some(previous) }
    }

    /// Source: `scoped_paint_chunk_properties.h:31-40,78-85`.
    pub fn transform(
        context: &'c RefCell<C>,
        transform: Arc<TransformPaintPropertyNode>,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
    ) -> Self {
        let mut properties = context
            .borrow()
            .ReadGraphicsContext(|graphics| graphics.chunk_properties());
        properties.transform = transform;
        Self::with_client(context, properties, id, client)
    }

    /// Source: `scoped_paint_chunk_properties.h:42-51,87-94`.
    pub fn clip(
        context: &'c RefCell<C>,
        clip: Arc<ClipPaintPropertyNode>,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
    ) -> Self {
        let mut properties = context
            .borrow()
            .ReadGraphicsContext(|graphics| graphics.chunk_properties());
        properties.clip = clip;
        Self::with_client(context, properties, id, client)
    }

    /// Source: `scoped_paint_chunk_properties.h:53-62,96-103`.
    pub fn effect(
        context: &'c RefCell<C>,
        effect: Arc<EffectPaintPropertyNode>,
        id: DisplayItemId,
        client: DisplayItemClientInfo,
    ) -> Self {
        let mut properties = context
            .borrow()
            .ReadGraphicsContext(|graphics| graphics.chunk_properties());
        properties.effect = effect;
        Self::with_client(context, properties, id, client)
    }
}

/// Source: `scoped_paint_chunk_properties.h:68-75`.
///
/// Restoring the property state deliberately does not restore the previous
/// chunk ID. A following chunk receives a new scope ID or its first display
/// item's ID, exactly as required by the source lifetime contract.
impl<C: GraphicsContextOwner> Drop for ScopedPaintChunkProperties<'_, C> {
    fn drop(&mut self) {
        // The state moved out on entry goes back by move; an unchanged
        // current state (same nodes) is kept as is.
        if let Some(previous) = self.previous.take() {
            self.context
                .borrow_mut()
                .WithGraphicsContext(|graphics| graphics.restore_chunk_properties(previous));
        }
    }
}
