use super::*;
use foundation::{shape_path::ShapePathBuilder, svg_path_byte_stream::NativePathSink};
use gfx::PointF as P;
use layout_geometry::shape_path_measure::{IPathMeasureEngine, PathMeasureEngine};
use skia::{
    include::core::SkSurfaceProps::SkSurfaceProps,
    raster_target::{PixelFormat, RasterTarget},
    src::core::{
        SkColorSpace::SkColorSpace, SkContourMeasure::SkContourMeasureIter, SkPoint::SkPoint,
    },
};

fn paths() -> Vec<ShapePath> {
    let mut b = ShapePathBuilder::default();
    b.MoveTo(P::new(-4.5, 2.5));
    b.LineTo(P::new(19.25, 4.125));
    b.LineTo(P::new(10., 21.));
    b.Close();
    let triangle = b.Finish();
    let mut b = ShapePathBuilder::default();
    b.MoveTo(P::new(0., 1.));
    b.CubicTo(P::new(30., -7.), P::new(4., 16.), P::new(26., 13.));
    b.QuadTo(P::new(7., 24.), P::new(1., 12.));
    let curve = b.Finish();
    let mut b = ShapePathBuilder::default();
    b.Oval(gfx::RectF::new(
        P::new(0.5, 0.125),
        gfx::SizeF::new(28., 18.),
    ));
    let oval = b.Finish();
    let mut b = ShapePathBuilder::default();
    b.even_odd = true;
    for d in [1., 4.] {
        b.MoveTo(P::new(d, d));
        b.LineTo(P::new(29. - d, d));
        b.LineTo(P::new(29. - d, 19. - d));
        b.LineTo(P::new(d, 19. - d));
        b.Close();
    }
    vec![triangle, curve, oval, b.Finish()]
}

#[test]
fn a8_matches_canvas_alpha_and_leaves_padding_untouched() {
    for (index, path) in paths().iter().enumerate() {
        let mut pixels = vec![0; 30 * 20 * 4];
        let props = SkSurfaceProps::default();
        let mut target = RasterTarget::new_with_color_space(
            &mut pixels,
            30,
            20,
            120,
            PixelFormat::Bgra8888,
            Some(SkColorSpace::MakeSRGB()),
            Some(&props),
        )
        .unwrap();
        let mut paint = SkPaint::default();
        paint.setColor(0xff000000);
        paint.setAntiAlias(true);
        unsafe { target.draw_path(&native_path(path), &paint).unwrap() };
        target.finish().unwrap();
        let mut alpha = vec![0; 32 * 20];
        for row in alpha.chunks_exact_mut(32) {
            row[30..].fill(0xab);
        }
        ShapeCoverageEngine
            .Rasterize(
                path,
                CoverageTarget {
                    size: gfx::Size::new(30, 20),
                    stride: 32,
                    alpha: &mut alpha,
                },
            )
            .unwrap();
        for (y, row) in alpha.chunks_exact(32).enumerate() {
            assert_eq!(&row[30..], &[0xab, 0xab]);
            for x in 0..30 {
                assert_eq!(
                    row[x],
                    pixels[(y * 30 + x) * 4 + 3],
                    "path {index}, pixel {x},{y}"
                );
            }
        }
    }
}

#[test]
fn rejects_invalid_a8_storage_before_drawing() {
    let path = &paths()[0];
    for stride in [3, 5, usize::MAX] {
        let mut data = [0x55; 16];
        let target = CoverageTarget {
            size: gfx::Size::new(4, 4),
            stride,
            alpha: &mut data,
        };
        assert_eq!(
            ShapeCoverageEngine.Rasterize(path, target),
            Err(CoverageError::InvalidTarget)
        );
        assert_eq!(data, [0x55; 16]);
    }
}

#[test]
fn neutral_path_measure_matches_skia_contours() {
    for (i, path) in paths().iter().enumerate() {
        let measure = PathMeasureEngine.Measure(path);
        let native = native_path(path);
        let mut iter = SkContourMeasureIter::new(&native, false, 1.);
        let mut length = 0.;
        loop {
            let contour = iter.next();
            if !contour.is_some() {
                break;
            }
            for t in [0.125, 0.5, 0.875] {
                let d = contour.length() * t;
                let mut pos = SkPoint::default();
                let mut dir = SkPoint::default();
                assert!(contour.getPosTan(d, Some(&mut pos), Some(&mut dir)));
                let actual = measure.PointAndTangent(length + d);
                let error = (pos.fX - actual.point.x()).hypot(pos.fY - actual.point.y());
                assert!(error < 0.001, "path {i} t={t} position error {error}");
                let delta =
                    (actual.tangent_in_degrees - dir.fY.atan2(dir.fX).to_degrees()).to_radians();
                assert!(
                    delta.sin().abs() < 0.0001 && delta.cos() > 0.,
                    "path {i} tangent error {delta}"
                );
            }
            length += contour.length();
        }
        assert!(
            (measure.Length() - length).abs() < 0.001,
            "path {i}: {} vs {length}",
            measure.Length()
        );
        assert_eq!(measure.IsClosed(), i != 1);
    }
}
