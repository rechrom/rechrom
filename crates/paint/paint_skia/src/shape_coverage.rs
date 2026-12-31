//! Blink shape.cc coverage draw. Use Skia's scan converter directly on
//! the caller's A8 rows, without creating a canvas or a color surface.
use layout_geometry::{
    shape_coverage::{CoverageError, CoverageTarget, IShapeCoverageEngine},
    shape_path::{PathVerb, ShapePath},
};
use skia::{
    include::core::SkPathTypes::SkPathFillType,
    src::core::{
        SkBlitter_A8::SkA8_Coverage_Blitter, SkImageInfo::SkImageInfo, SkPaint::SkPaint,
        SkPath::SkPath, SkPathBuilder::SkPathBuilder, SkPathEnums::SkResolveConvexity,
        SkPathPriv::SkPathPriv, SkPixmap::SkPixmap, SkRect::SkIRect, SkRegion::SkRegion,
        SkScan::SkScan,
    },
};

pub struct ShapeCoverageEngine;

fn native_path(path: &ShapePath) -> SkPath {
    let mut builder = SkPathBuilder::with_fill_type(if path.even_odd {
        SkPathFillType::kEvenOdd
    } else {
        SkPathFillType::kWinding
    });
    for c in path.commands.iter() {
        match c.verb {
            PathVerb::kMoveTo => {
                builder.moveToXY(c.point.x as f32, c.point.y as f32);
            }
            PathVerb::kLineTo => {
                builder.lineToXY(c.point.x as f32, c.point.y as f32);
            }
            PathVerb::kQuadraticTo => {
                builder.quadToXY(
                    c.control1.x as f32,
                    c.control1.y as f32,
                    c.point.x as f32,
                    c.point.y as f32,
                );
            }
            PathVerb::kConicTo => {
                builder.conicToXY(
                    c.control1.x as f32,
                    c.control1.y as f32,
                    c.point.x as f32,
                    c.point.y as f32,
                    c.conic_weight as f32,
                );
            }
            PathVerb::kCubicTo => {
                builder.cubicToXY(
                    c.control1.x as f32,
                    c.control1.y as f32,
                    c.control2.x as f32,
                    c.control2.y as f32,
                    c.point.x as f32,
                    c.point.y as f32,
                );
            }
            PathVerb::kClose => {
                builder.close();
            }
        }
    }
    builder.detach(None)
}

impl IShapeCoverageEngine for ShapeCoverageEngine {
    fn Rasterize(&self, path: &ShapePath, target: CoverageTarget<'_>) -> Result<(), CoverageError> {
        target.Validate()?;
        let (w, h) = (target.size.width(), target.size.height());
        let native = native_path(path);
        let raw =
            SkPathPriv::Raw(&native, SkResolveConvexity::kYes).ok_or(CoverageError::InvalidPath)?;
        let clip = SkRegion::from_rect(SkIRect::MakeWH(w, h));
        let info = SkImageInfo::MakeA8(w, h);
        let pixels = SkPixmap::new(&info, target.alpha.as_mut_ptr(), target.stride);
        // SAFETY: Validate checked stride and storage for every clipped row.
        // The exclusive byte slice and path outlive this synchronous scan.
        unsafe {
            let mut blitter =
                std::pin::pin!(SkA8_Coverage_Blitter::new(&pixels, &SkPaint::default()));
            SkScan::AntiFillPath(&raw, &clip, blitter.as_mut(), false);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
