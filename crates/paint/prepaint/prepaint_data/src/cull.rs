//! Per-occurrence cull inputs and a scoped writer for the two layer rectangles.
use crate::fragment::PrePaintFragmentData;
use layout::result::PaintFragmentCursor;
use paint_artifact::{CullRect, PaintRect};

/// Inputs already computed by ObjectPaintProperties during the same PrePaint
/// lifecycle. Special recording reuses them without reinterpreting CSS.
#[derive(Clone, Copy, Debug, Default)]
pub struct CullRectDecisionInputs {
    pub has_filter_that_moves_pixels: bool,
    pub has_perspective: bool,
    pub has_active_transform_animation: bool,
    pub has_non_composited_transform: bool,
}

impl From<[bool; 4]> for CullRectDecisionInputs {
    fn from([moves, perspective, animated, non_composited]: [bool; 4]) -> Self {
        Self {
            has_filter_that_moves_pixels: moves,
            has_perspective: perspective,
            has_active_transform_animation: animated,
            has_non_composited_transform: non_composited,
        }
    }
}

/// The walk lends only this layer's two cull slots to the selected updater.
/// The property store, walk record and source lease stay with PrePaint.
pub struct FragmentCullRects<'a>(&'a mut PrePaintFragmentData);

impl<'a> FragmentCullRects<'a> {
    /// Source: cull_rect_updater.cc:51-90,393-435. Only PaintLayers store
    /// these rectangles. Detached test fragments may have no sidecar.
    ///
    /// # Safety
    /// The caller must have exclusive access to this occurrence's PrePaint
    /// data for the returned borrow (PaintFragmentCursor::PrePaintDataMut).
    pub unsafe fn ForLayer(cursor: PaintFragmentCursor<'a>) -> Option<Self> {
        if cursor.PrePaintSlot().is_none() || cursor.OwnPaintLayer().is_none() {
            return None;
        }
        Some(Self(unsafe {
            cursor.PrePaintDataMut::<PrePaintFragmentData>()
        }))
    }

    pub fn Get(&self) -> (CullRect, CullRect) {
        (self.0.GetCullRect(), self.0.GetContentsCullRect())
    }

    /// Leave unchanged slots alone so a default rect needs no RareData.
    pub fn Set(self, rect: CullRect, contents: CullRect) {
        if self.0.GetCullRect() != rect {
            self.0.SetCullRect(rect);
        }
        if self.0.GetContentsCullRect() != contents {
            self.0.SetContentsCullRect(contents);
        }
    }
}

/// Rechrom uses None for an infinite cull rect.
#[inline]
pub fn RetainedCullRect(rect: Option<PaintRect>) -> CullRect {
    rect.map_or_else(CullRect::Infinite, CullRect::FromRect)
}
