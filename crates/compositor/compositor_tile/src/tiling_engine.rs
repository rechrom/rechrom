//! Picture-layer tiling decisions on the impl sequence. The layer owns the
//! set, the set owns each resolution, and only the algorithms are shared.
pub use crate::picture_layer_tiling::ranking::{
    ITilePredecodeEngine, ITileRankingEngine, TilePredecodeEngine, TileRankingContext,
    TileRankingEngine,
};
pub use crate::picture_layer_tiling::visibility::{
    ITileOcclusionEngine, ITileRequirementEngine, TileActivationContext, TileOcclusionContext,
    TileOcclusionEngine, TileRequirementEngine, TileTwin, TileVisibility,
};

mod tile_reuse;
pub use tile_reuse::{
    ITileInvalidationEngine, ITileReuseEngine, InvalidatedTiles, TileInvalidation,
    TileInvalidationEngine, TileReuseContext, TileReuseEngine,
};

use crate::{
    picture_layer_tiling::{PictureLayerTiling, PictureLayerTilingState},
    picture_layer_tiling_set::PictureLayerTilingSet,
    picture_layer_tiling_types::{PictureLayerTilingClientId, PictureLayerTilingContext},
    tile_types::{PictureLayerTilingId, RasterSource, RasterTransform},
    PictureLayerTilingSetId, TileMemoryLimitPolicy, WhichTree,
};
use compositor_tree::geometry::{Rect, RectF, ToEnclosingRect};
use std::{rc::Rc, sync::Arc};

pub struct PictureLayerTilingSetInit {
    pub identity: PictureLayerTilingSetId,
    pub tree: WhichTree,
    pub client: PictureLayerTilingClientId,
    pub tiling_interest_area_padding: i32,
    pub skewport_target_time_in_seconds: f32,
    pub skewport_extrapolation_limit_in_screen_pixels: i32,
    pub max_preraster_distance: f32,
}

// Kept: cc::PictureLayerImpl::CreatePictureLayerTilingSet (cc/layers/picture_layer_impl.cc:1719-1730).
pub trait IPictureLayerTilingSetEngine {
    fn CreateSet(&self, init: PictureLayerTilingSetInit) -> Box<PictureLayerTilingSet>;
}

pub struct PictureLayerTilingSetEngine {
    tilings: Rc<dyn IPictureLayerTilingEngine>,
    geometry: Rc<dyn ITilingPriorityGeometryEngine>,
}

impl PictureLayerTilingSetEngine {
    pub fn new(
        tilings: Rc<dyn IPictureLayerTilingEngine>,
        geometry: Rc<dyn ITilingPriorityGeometryEngine>,
    ) -> Self {
        Self { tilings, geometry }
    }
}

impl Default for PictureLayerTilingSetEngine {
    fn default() -> Self {
        Self::new(
            Rc::new(PictureLayerTilingEngine::default()),
            Rc::new(TilingPriorityGeometryEngine),
        )
    }
}

impl IPictureLayerTilingSetEngine for PictureLayerTilingSetEngine {
    fn CreateSet(&self, init: PictureLayerTilingSetInit) -> Box<PictureLayerTilingSet> {
        Box::new(PictureLayerTilingSet::new(
            init,
            self.tilings.clone(),
            self.geometry.clone(),
        ))
    }
}

/// The source is moved into the new tiling. The size query borrows the
/// live layer only during construction.
pub struct PictureLayerTilingInit<'a> {
    pub id: PictureLayerTilingId,
    pub client: PictureLayerTilingClientId,
    pub tree: WhichTree,
    pub raster_transform: &'a RasterTransform,
    pub raster_source: Arc<RasterSource>,
    pub min_preraster_distance: f32,
    pub max_preraster_distance: f32,
    pub can_use_lcd_text: bool,
    pub(crate) context: &'a mut dyn PictureLayerTilingContext,
}

// Kept: cc::PictureLayerTiling (cc/tiles/picture_layer_tiling.cc:33-75,483-527).
pub trait IPictureLayerTilingEngine {
    fn CreateTiling(&self, init: PictureLayerTilingInit<'_>) -> Box<PictureLayerTiling>;
    /// None means the current memory policy permits no intersecting tiles.
    fn LiveTilesRect(
        &self,
        tiling: &PictureLayerTilingState,
        policy: TileMemoryLimitPolicy,
        slimming: bool,
    ) -> Option<Rect>;
}

/// One shared set per factory. Each resolution keeps a single reference,
/// including when only its state is borrowed during resource traversal.
pub struct TilingPolicies {
    pub reuse: Rc<dyn ITileReuseEngine>,
    pub invalidation: Rc<dyn ITileInvalidationEngine>,
    pub requirements: Rc<dyn ITileRequirementEngine>,
    pub occlusion: Rc<dyn ITileOcclusionEngine>,
    pub ranking: Rc<dyn ITileRankingEngine>,
    pub predecode: Rc<dyn ITilePredecodeEngine>,
}

pub struct PictureLayerTilingEngine {
    policies: Rc<TilingPolicies>,
}

impl PictureLayerTilingEngine {
    pub fn new(
        reuse: Rc<dyn ITileReuseEngine>,
        invalidation: Rc<dyn ITileInvalidationEngine>,
        requirements: Rc<dyn ITileRequirementEngine>,
        occlusion: Rc<dyn ITileOcclusionEngine>,
        ranking: Rc<dyn ITileRankingEngine>,
        predecode: Rc<dyn ITilePredecodeEngine>,
    ) -> Self {
        Self {
            policies: Rc::new(TilingPolicies {
                reuse,
                invalidation,
                requirements,
                occlusion,
                ranking,
                predecode,
            }),
        }
    }
}

impl Default for PictureLayerTilingEngine {
    fn default() -> Self {
        Self::new(
            Rc::new(TileReuseEngine),
            Rc::new(TileInvalidationEngine),
            Rc::new(TileRequirementEngine),
            Rc::new(TileOcclusionEngine),
            Rc::new(TileRankingEngine),
            Rc::new(TilePredecodeEngine),
        )
    }
}

impl IPictureLayerTilingEngine for PictureLayerTilingEngine {
    fn CreateTiling(&self, init: PictureLayerTilingInit<'_>) -> Box<PictureLayerTiling> {
        Box::new(PictureLayerTiling::new(init, self.policies.clone()))
    }

    fn LiveTilesRect(
        &self,
        tiling: &PictureLayerTilingState,
        policy: TileMemoryLimitPolicy,
        slimming: bool,
    ) -> Option<Rect> {
        if !slimming {
            return Some(*tiling.current_eventually_rect());
        }
        let mut live = *tiling.current_visible_rect();
        let mut draws = tiling.has_visible_rect_tiles();
        if policy >= TileMemoryLimitPolicy::ALLOW_PREPAINT_ONLY {
            if tiling.has_skewport_rect_tiles() {
                live.Union(*tiling.current_skewport_rect());
                draws = true;
            }
            if tiling.has_soon_border_rect_tiles() {
                live.Union(*tiling.current_soon_border_rect());
                draws = true;
            }
        }
        if policy >= TileMemoryLimitPolicy::ALLOW_ANYTHING && tiling.has_eventually_rect_tiles() {
            live.Union(*tiling.current_eventually_rect());
            draws = true;
        }
        draws.then_some(live)
    }
}

const kSoonBorderDistanceViewportPercentage: f32 = 0.15;
pub(crate) const kMaxSoonBorderDistanceInScreenPixels: f32 = 312.0;

// Source: cc/tiles/picture_layer_tiling_set.h:152-160
#[derive(Clone, Copy)]
pub struct FrameVisibleRect {
    pub visible_rect_in_layer_space: Rect,
    pub frame_time_in_seconds: f64,
}
impl FrameVisibleRect {
    pub(crate) fn new(rect: Rect, time_in_seconds: f64) -> Self {
        Self {
            visible_rect_in_layer_space: rect,
            frame_time_in_seconds: time_in_seconds,
        }
    }
}

/// All coordinates are in layer space. History belongs to the resident set.
pub struct TilingPriorityInput<'a> {
    pub visible: Rect,
    pub frame_time: f64,
    pub ideal_scale: f32,
    pub tiling_interest_area_padding: i32,
    pub skewport_target_time_in_seconds: f32,
    pub skewport_extrapolation_limit_in_screen_pixels: i32,
    pub history: &'a [FrameVisibleRect],
    pub raster_source: Option<&'a RasterSource>,
}

#[derive(Default)]
pub struct TilingPriorityRects {
    pub visible: Rect,
    pub skewport: Rect,
    pub soon: Rect,
    pub eventually: Rect,
}

// Kept: cc::PictureLayerTilingSet::UpdatePriorityRects (cc/tiles/picture_layer_tiling_set.cc:399-518).
pub trait ITilingPriorityGeometryEngine {
    fn ComputePriorityRects(&self, input: TilingPriorityInput<'_>) -> TilingPriorityRects;
}

pub struct TilingPriorityGeometryEngine;

impl ITilingPriorityGeometryEngine for TilingPriorityGeometryEngine {
    fn ComputePriorityRects(&self, input: TilingPriorityInput<'_>) -> TilingPriorityRects {
        let visible = input.visible;
        if visible.IsEmpty() {
            return TilingPriorityRects::default();
        }
        let mut interest = RectF::from(visible);
        let inset = -input.tiling_interest_area_padding as f32 / input.ideal_scale;
        interest.InsetTLBR(inset, inset, inset, inset);
        let bounds = input
            .raster_source
            .expect("priority update raster source")
            .recorded_bounds();
        if !interest.Intersects(&RectF::from(bounds)) {
            return TilingPriorityRects::default();
        }
        let eventually = ToEnclosingRect(interest);
        let skewport = input.ComputeSkewport(eventually);
        let soon = input.ComputeSoonBorderRect(eventually);
        TilingPriorityRects {
            visible,
            skewport,
            soon,
            eventually,
        }
    }
}

impl TilingPriorityInput<'_> {
    // Source: cc/tiles/picture_layer_tiling_set.h:201-203
    // Source: cc/tiles/picture_layer_tiling_set.cc:399-449
    fn ComputeSkewport(&self, eventually: Rect) -> Rect {
        let visible_rect_in_layer_space = self.visible;
        let current_frame_time_in_seconds = self.frame_time;
        let ideal_contents_scale = self.ideal_scale;
        let mut skewport = visible_rect_in_layer_space;
        if skewport.IsEmpty() || self.history.is_empty() {
            return skewport;
        }
        let historical_frame = self.history.first().unwrap();
        let time_delta = current_frame_time_in_seconds - historical_frame.frame_time_in_seconds;
        if time_delta == 0.0 {
            return skewport;
        }
        let extrapolation_multiplier = f64::from(self.skewport_target_time_in_seconds) / time_delta;
        let old_x = historical_frame.visible_rect_in_layer_space.x();
        let old_y = historical_frame.visible_rect_in_layer_space.y();
        let old_right = historical_frame.visible_rect_in_layer_space.right();
        let old_bottom = historical_frame.visible_rect_in_layer_space.bottom();
        let new_x = visible_rect_in_layer_space.x();
        let new_y = visible_rect_in_layer_space.y();
        let new_right = visible_rect_in_layer_space.right();
        let new_bottom = visible_rect_in_layer_space.bottom();
        let inset_x = (f64::from(new_x - old_x) * extrapolation_multiplier) as i32;
        let inset_y = (f64::from(new_y - old_y) * extrapolation_multiplier) as i32;
        let inset_right = (f64::from(old_right - new_right) * extrapolation_multiplier) as i32;
        let inset_bottom = (f64::from(old_bottom - new_bottom) * extrapolation_multiplier) as i32;
        let skewport_extrapolation_limit_in_layer_pixels =
            (self.skewport_extrapolation_limit_in_screen_pixels as f32 / ideal_contents_scale)
                as i32;
        let mut max_skewport = skewport;
        let inset = -skewport_extrapolation_limit_in_layer_pixels;
        max_skewport.InsetTLBR(inset, inset, inset, inset);
        skewport.InsetTLBR(inset_y, inset_x, inset_bottom, inset_right);
        skewport.Union(visible_rect_in_layer_space);
        skewport.Intersect(max_skewport);
        skewport.Union(visible_rect_in_layer_space);
        skewport.Intersect(eventually);
        skewport
    }
    // Source: cc/tiles/picture_layer_tiling_set.h:204-205
    // Source: cc/tiles/picture_layer_tiling_set.cc:451-463
    fn ComputeSoonBorderRect(&self, eventually: Rect) -> Rect {
        let visible_rect = self.visible;
        let ideal_contents_scale = self.ideal_scale;
        let max_dimension = visible_rect.width().max(visible_rect.height());
        // Native std::min<int> converts each floating operand to int first.
        let distance = ((kMaxSoonBorderDistanceInScreenPixels * ideal_contents_scale) as i32)
            .min((max_dimension as f32 * kSoonBorderDistanceViewportPercentage) as i32);
        let mut soon_border_rect = visible_rect;
        soon_border_rect.InsetTLBR(-distance, -distance, -distance, -distance);
        soon_border_rect.Intersect(eventually);
        soon_border_rect
    }
}
