//! The Skia path operations cc/paint records use: compiling Paint's path into
//! an SkPath and the stroke geometry Blink's Path / PaintChunksToCcLayer
//! delegate to Skia. cc/paint runs on both threads in Chromium.
//! Source: cc/paint/paint_op.h (SkPath operands),
//! third_party/blink/renderer/platform/graphics/path.cc (StrokeBoundingRect,
//! StrokePath).

use crate::skia_region::SkPath;
use compositor_tree::geometry::{RRectF, RectF, Vector2dF};
use paint_artifact::cc::paint::paint_flags::{Cap, Join};
use paint_artifact::paint_clip_path::PaintPath;

/// cc's reads of the SkPath value (SkPath::isRRect, getBounds, countPoints,
/// countVerbs, isFinite, isConvex, isVolatile, isInverseFillType) projected to
/// gfx values.
// Kept: Rust orphan rule: methods on the foreign skia SkPath value, impl in cc_paint
pub trait Path {
    fn AsRRect(&self) -> Option<RRectF>;
    fn bounds(&self) -> RectF;
    fn count_points(&self) -> i32;
    fn count_verbs(&self) -> i32;
    fn is_finite(&self) -> bool;
    fn is_convex(&self) -> bool;
    fn is_volatile(&self) -> bool;
    fn is_inverse_fill_type(&self) -> bool;
}

impl Path for SkPath {
    fn AsRRect(&self) -> Option<RRectF> {
        let mut rr = skia::src::core::SkRRect::SkRRect::default();
        self.isRRect(Some(&mut rr)).then(|| {
            let b = rr.getBounds();
            RRectF {
                rect: RectF::FromXYWH(b.fLeft, b.fTop, b.fRight - b.fLeft, b.fBottom - b.fTop),
                corner_radii: std::array::from_fn(|i| {
                    let r = rr.all_radii()[i];
                    Vector2dF::new(r.fX, r.fY)
                }),
            }
        })
    }
    fn bounds(&self) -> RectF {
        let b = self.getBounds();
        RectF::FromXYWH(b.fLeft, b.fTop, b.fRight - b.fLeft, b.fBottom - b.fTop)
    }
    fn count_points(&self) -> i32 {
        self.countPoints() as i32
    }
    fn count_verbs(&self) -> i32 {
        self.countVerbs()
    }
    fn is_finite(&self) -> bool {
        self.isFinite()
    }
    fn is_convex(&self) -> bool {
        self.isConvex()
    }
    fn is_volatile(&self) -> bool {
        self.isVolatile()
    }
    fn is_inverse_fill_type(&self) -> bool {
        self.isInverseFillType()
    }
}

/// Compile one immutable Paint-owned path into its SkPath value.
pub fn FromPaintPath(path: &PaintPath) -> SkPath {
    paint_skia::path::FromPaintPath(path)
}

/// Blink Path::StrokeBoundingRect delegates this geometry to Skia.
pub fn StrokeBounds(path: &PaintPath, width: f32, resolution_scale: f32) -> Option<RectF> {
    if !width.is_finite() || !resolution_scale.is_finite() || resolution_scale <= 0.0 {
        return None;
    }
    use skia::src::core::{
        SkPathBuilder::SkPathBuilder,
        SkStrokeRec::{InitStyle, SkStrokeRec},
    };
    let path = FromPaintPath(path);
    if !path.isFinite() || path.isEmpty() {
        return None;
    }
    let stroked = if width == 0.0 {
        path
    } else {
        let mut stroke = SkStrokeRec::new(InitStyle::kHairline_InitStyle);
        stroke.setStrokeStyle(width, false);
        stroke.setResScale(resolution_scale);
        let mut builder = SkPathBuilder::new();
        stroke
            .applyToPath(&mut builder, &path)
            .then(|| builder.detach(None))?
    };
    let bounds = stroked.computeTightBounds();
    [bounds.fLeft, bounds.fTop, bounds.fRight, bounds.fBottom]
        .into_iter()
        .all(f32::is_finite)
        .then(|| {
            RectF::FromXYWH(
                bounds.fLeft,
                bounds.fTop,
                bounds.fRight - bounds.fLeft,
                bounds.fBottom - bounds.fTop,
            )
        })
}

/// Path::StrokePath is a Skia geometry operation. Paint retains the
/// backend-neutral path and stroke inputs; the filled outline is materialized
/// only at the compositor boundary.
pub fn StrokePath(
    path: &PaintPath,
    width: f32,
    cap: Cap,
    join: Join,
    miter_limit: f32,
    dash_intervals: &[f32],
    dash_phase: f32,
    resolution_scale: f32,
) -> Option<SkPath> {
    let path = FromPaintPath(path);
    StrokeBackendPath(
        &path,
        width,
        cap,
        join,
        miter_limit,
        dash_intervals,
        dash_phase,
        resolution_scale,
    )
}

/// SkStrokeRec (with an optional SkDashPathEffect) applied to an SkPath.
pub fn StrokeBackendPath(
    path: &SkPath,
    width: f32,
    cap: Cap,
    join: Join,
    miter_limit: f32,
    dash_intervals: &[f32],
    dash_phase: f32,
    resolution_scale: f32,
) -> Option<SkPath> {
    if !width.is_finite()
        || width < 0.0
        || !miter_limit.is_finite()
        || !dash_phase.is_finite()
        || !resolution_scale.is_finite()
        || resolution_scale <= 0.0
        || dash_intervals.iter().any(|value| !value.is_finite())
        || !path.isFinite()
        || path.isEmpty()
    {
        return None;
    }
    use skia::src::{
        core::{
            SkPaint::{Cap as SkCap, Join as SkJoin},
            SkPathBuilder::SkPathBuilder,
            SkStrokeRec::{InitStyle, SkStrokeRec},
        },
        effects::SkDashPathEffect,
    };
    let mut stroke = SkStrokeRec::new(InitStyle::kHairline_InitStyle);
    stroke.setStrokeStyle(width, false);
    stroke.setStrokeParams(
        match cap {
            Cap::kButt_Cap => SkCap::kButt_Cap,
            Cap::kRound_Cap => SkCap::kRound_Cap,
            Cap::kSquare_Cap => SkCap::kSquare_Cap,
        },
        match join {
            Join::kMiter_Join => SkJoin::kMiter_Join,
            Join::kRound_Join => SkJoin::kRound_Join,
            Join::kBevel_Join => SkJoin::kBevel_Join,
        },
        miter_limit,
    );
    stroke.setResScale(resolution_scale);
    let mut filtered = SkPathBuilder::new();
    let filtered_path = if dash_intervals.is_empty() {
        None
    } else {
        let effect = SkDashPathEffect::Make(dash_intervals, dash_phase);
        effect
            .get()
            .filter(|effect| effect.filterPathWithoutCTM(&mut filtered, path, &mut stroke))
            .map(|_| filtered.detach(None))
    };
    let source = filtered_path.as_ref().unwrap_or(path);
    if stroke.isFillStyle() {
        return Some(source.clone());
    }
    let mut outline = SkPathBuilder::new();
    stroke
        .applyToPath(&mut outline, source)
        .then(|| outline.detach(None))
}
