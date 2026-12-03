//! The cc layer a Blink ForeignLayerDisplayItem carries (video
//! SurfaceLayers, plugin layers). Moved from runtime/paint/pending_values.rs:
//! the main LayerTreeHost creates it (CreateVideoSurfaceForeignLayer), so it
//! is a cc-side value; it names only the paint_artifact ForeignLayer
//! interface, never a Blink compositing type.
// Source: third_party/blink/renderer/platform/graphics/paint/
//         foreign_layer_display_item.h:46 (scoped_refptr<cc::Layer> layer_).
use std::sync::Arc;

/// The `scoped_refptr<cc::Layer> layer_` of a ForeignLayerDisplayItem
/// (foreign_layer_display_item.h:46): the resident cc layer owner carried
/// through Paint's type-erased
/// `scoped_refptr` boundary. Bounds are captured from the same layer at record
/// time, exactly when Blink's ForeignLayerDisplayItem constructor reads them.
#[derive(Clone)]
pub struct ForeignLayerRef {
    layer: crate::cc::layers::layer::LayerRef,
    bounds: Arc<std::sync::RwLock<paint_artifact::ForeignLayerSize>>,
}

impl ForeignLayerRef {
    pub fn new(
        layer: crate::cc::layers::layer::LayerRef,
        c: &crate::cc::layers::layer::LayerContext<'_>,
    ) -> Self {
        let bounds = *layer.bounds(c);
        Self {
            layer,
            bounds: Arc::new(std::sync::RwLock::new(
                paint_artifact::ForeignLayerSize {
                    width: bounds.width() as f64,
                    height: bounds.height() as f64,
                },
            )),
        }
    }

    pub fn Layer(&self) -> &crate::cc::layers::layer::LayerRef {
        &self.layer
    }
}

impl paint_artifact::ForeignLayer for ForeignLayerRef {
    fn LayerId(&self) -> i32 {
        self.layer.id()
    }

    fn Bounds(&self) -> paint_artifact::ForeignLayerSize {
        *self
            .bounds
            .read()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn SetBounds(&self, bounds: paint_artifact::ForeignLayerSize) {
        *self
            .bounds
            .write()
            .unwrap_or_else(|error| error.into_inner()) = bounds;
    }

    fn EqualsLayer(&self, other: &dyn paint_artifact::ForeignLayer) -> bool {
        other
            .AsAny()
            .downcast_ref::<Self>()
            .is_some_and(|other| self.layer == other.layer)
    }

    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
}
