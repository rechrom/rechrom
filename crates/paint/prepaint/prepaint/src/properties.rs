//! Operations on the document's live property nodes between walks.
use crate::PrePaintTreeWalk;
use paint_artifact::paint_property_tree::{
    ClipPaintPropertyNode, CompositorUpdateCause, PaintPropertyOwner,
};
use paint_input_types::layout_input::{Offset, StickyPositionPaintData};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Paint fills in Layout's current values for existing translation slots.
/// The keys identify owners. No property node or write access leaves the walk.
#[derive(Default)]
pub struct ScrollTranslationInputs {
    pub scroll: BTreeMap<PaintPropertyOwner, Offset>,
    pub sticky: BTreeMap<PaintPropertyOwner, (Offset, StickyPositionPaintData)>,
}

impl PrePaintTreeWalk {
    pub fn CompositorUpdate(&self) -> (u64, CompositorUpdateCause) {
        let store = &self.document.property_node_store;
        (
            store.CompositorUpdateGeneration(),
            store.CompositorUpdateCause(),
        )
    }

    pub fn SetPaintArtifactCompositorNeedsUpdate(&mut self, path: &'static str) {
        self.document
            .property_node_store
            .SetPaintArtifactCompositorNeedsUpdate(path);
    }

    pub fn ViewportClip(&self) -> Option<&Arc<ClipPaintPropertyNode>> {
        self.document.property_node_store.viewport_clip()
    }

    pub fn ScrollTranslationInputs(&self) -> ScrollTranslationInputs {
        let store = &self.document.property_node_store;
        ScrollTranslationInputs {
            scroll: store.scroll_offsets(),
            sticky: store.sticky_offsets(),
        }
    }

    /// Source: paint_property_tree_builder.cc:917-1037,3769-3828.
    /// Validate all translations before writing any resident node. Paint
    /// checks coverage against the updated nodes and may still repaint.
    pub fn UpdateScrollTranslations(&mut self, inputs: ScrollTranslationInputs) -> bool {
        let store = &mut self.document.property_node_store;
        let Some(updates) = store.retained_scroll_update(&inputs.scroll, &inputs.sticky) else {
            return false;
        };
        let remap_culls = updates
            .iter()
            .any(|change| change.ChangesNonScrollTranslation());
        paint_artifact::property_cell::with_writer(|writer| {
            store.ApplyRetainedScrollUpdate(writer, &updates);
        });
        // A sticky change moves the cull mapping. Pure scrolling keeps
        // the expanded window in scroll contents coordinates.
        if remap_culls {
            self.PropertyValuesChangedOutsideWalk();
        }
        true
    }
}
