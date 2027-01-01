/*
 * Copyright (C) 2002, 2003 The Karbon Developers
 * Copyright (C) 2006 Alexander Kellett <lypanov@kde.org>
 * Copyright (C) 2006, 2007 Rob Buis <buis@kde.org>
 * Copyright (C) 2007, 2009 Apple Inc. All rights reserved.
 * Copyright (C) Research In Motion Limited 2010. All rights reserved.
 * Copyright (C) 2004, 2005, 2006, 2007, 2008 Nikolas Zimmermann
 * <zimmermann@kde.org>
 * Copyright (C) 2004, 2005 Rob Buis <buis@kde.org>
 * Copyright (C) 2007 Eric Seidel <eric@webkit.org>
 * Copyright (C) Research In Motion Limited 2010. All rights reserved.
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 */
//! Blink SVGPathQuery over the DOM path data. Drawing keeps the native
//! rational conics. Length queries traverse SVGPathNormalizer's cubics.
#![allow(non_snake_case)]

use foundation::{
    blink_geometry::transforms::affine_transform::AffineTransform,
    path_traversal_state::PathTraversalState, svg_path_byte_stream::NativePathSink,
    svg_path_string_source::BuildPathFromString, WindRule,
};
use gfx::PointF;

enum Segment {
    Move(PointF),
    Line(PointF),
    Cubic(PointF, PointF, PointF),
    Close,
}

pub struct SVGPathQuery {
    segments: Vec<Segment>,
}

// Source: core/svg/svg_path_query.cc:32-119. Normalize the path once so
// getPointAtLength can clamp to the total and then traverse the same sequence.
impl SVGPathQuery {
    pub fn new(data: &str) -> Self {
        let mut normalizer = SVGPathNormalizer::default();
        BuildPathFromString(data, &mut normalizer);
        Self {
            segments: normalizer.segments,
        }
    }

    pub fn IsEmpty(&self) -> bool {
        self.segments.is_empty()
    }

    pub fn GetTotalLength(&self) -> f32 {
        self.ExecuteQuery(None).TotalLength()
    }

    pub fn GetPointAtLength(&self, length: f32) -> PointF {
        self.ExecuteQuery(Some(length)).Current()
    }

    fn ExecuteQuery(&self, desired: Option<f32>) -> PathTraversalState {
        let mut state = PathTraversalState::new(desired);
        for segment in &self.segments {
            let done = match *segment {
                Segment::Move(p) => state.MoveTo(p),
                Segment::Line(p) => state.LineTo(p),
                Segment::Cubic(a, b, p) => state.CubicBezierTo(a, b, p),
                Segment::Close => state.CloseSubpath(),
            };
            if done {
                break;
            }
        }
        state
    }
}

// Source: core/svg/svg_path_parser.cc:33-166. NativeSvgPathBuilder already
// expands relative, horizontal, vertical and smooth commands. Retain the
// authored endpoints here, independently of rounding in the normalized arc.
#[derive(Default)]
struct SVGPathNormalizer {
    segments: Vec<Segment>,
    current: PointF,
    start: PointF,
}

impl NativePathSink for SVGPathNormalizer {
    fn MoveTo(&mut self, point: PointF) {
        self.segments.push(Segment::Move(point));
        self.current = point;
        self.start = point;
    }

    fn LineTo(&mut self, point: PointF) {
        self.segments.push(Segment::Line(point));
        self.current = point;
    }

    fn Close(&mut self) {
        self.segments.push(Segment::Close);
        self.current = self.start;
    }

    fn QuadTo(&mut self, control: PointF, point: PointF) {
        let blend = |p: PointF| {
            PointF::new(
                (p.x() + 2. * control.x()) * (1. / 3.),
                (p.y() + 2. * control.y()) * (1. / 3.),
            )
        };
        self.CubicTo(blend(self.current), blend(point), point);
    }

    fn CubicTo(&mut self, c1: PointF, c2: PointF, point: PointF) {
        self.segments.push(Segment::Cubic(c1, c2, point));
        self.current = point;
    }

    fn ArcToSvg(&mut self, radii: PointF, angle: f32, large: bool, sweep: bool, point: PointF) {
        if !self.DecomposeArcToCubic(radii, angle, large, sweep, point) {
            self.segments.push(Segment::Line(point));
        }
        self.current = point;
    }

    // These NativePathSink operations cannot occur in SVG path data.
    fn SetWindRule(&mut self, _: WindRule) {
        unreachable!()
    }
    fn ArcTo(&mut self, _: PointF, _: PointF, _: f32) {
        unreachable!()
    }
    fn Oval(&mut self, _: gfx::RectF) {
        unreachable!()
    }
    fn RoundedRect(&mut self, _: gfx::RectF, _: [PointF; 4]) {
        unreachable!()
    }
}

impl SVGPathNormalizer {
    // Source: core/svg/svg_path_parser.cc:169-276. Keep Blink's float
    // arithmetic around the double-precision affine transformations.
    fn DecomposeArcToCubic(
        &mut self,
        radii: PointF,
        angle: f32,
        large: bool,
        sweep: bool,
        target: PointF,
    ) -> bool {
        let mut rx = radii.x().abs();
        let mut ry = radii.y().abs();
        if rx == 0. || ry == 0. || target == self.current {
            return false;
        }
        let mut mid = self.current - target;
        mid.ScaleUniform(0.5);
        let mut transform = AffineTransform::default();
        transform.Rotate(-f64::from(angle));
        let mid = transform.MapPoint(&PointF::new(mid.x(), mid.y()));
        let radii_scale = mid.x() * mid.x() / (rx * rx) + mid.y() * mid.y() / (ry * ry);
        if radii_scale > 1. {
            rx *= radii_scale.sqrt();
            ry *= radii_scale.sqrt();
        }
        transform.MakeIdentity();
        transform.Scale(f64::from(1. / rx), f64::from(1. / ry));
        transform.Rotate(-f64::from(angle));
        let p1 = transform.MapPoint(&self.current);
        let p2 = transform.MapPoint(&target);
        let mut delta = p2 - p1;
        let square = (1. / delta.LengthSquared() - 0.25).max(0.);
        let mut factor = square.sqrt().min(f64::from(f32::MAX)) as f32;
        if sweep == large {
            factor = -factor;
        }
        delta.ScaleUniform(factor);
        let mut center = p1 + p2.OffsetFromOrigin();
        center.ScaleUniform(0.5);
        center.Offset(-delta.y(), delta.x());

        let theta1 = (p1 - center).SlopeAngleRadians();
        let theta2 = (p2 - center).SlopeAngleRadians();
        let mut arc = theta2 - theta1;
        if arc < 0. && sweep {
            arc += std::f32::consts::TAU;
        } else if arc > 0. && !sweep {
            arc -= std::f32::consts::TAU;
        }
        transform.MakeIdentity();
        transform.Rotate(f64::from(angle));
        transform.Scale(f64::from(rx), f64::from(ry));
        // The source margin prevents an extra segment at a quadrant boundary
        // due to rounding of atan2.
        let count = (arc / (std::f32::consts::FRAC_PI_2 + 0.001)).abs().ceil() as i32;
        for i in 0..count {
            let start = theta1 + i as f32 * arc / count as f32;
            let end = theta1 + (i + 1) as f32 * arc / count as f32;
            let t = (8. / 6.) * (0.25 * (end - start)).tan();
            if !t.is_finite() {
                return false;
            }
            let (sin_start, cos_start) = start.sin_cos();
            let (sin_end, cos_end) = end.sin_cos();
            let mut a = PointF::new(cos_start - t * sin_start, sin_start + t * cos_start);
            a.Offset(center.x(), center.y());
            let mut p = PointF::new(cos_end, sin_end);
            p.Offset(center.x(), center.y());
            let mut b = p;
            b.Offset(t * sin_end, -t * cos_end);
            self.segments.push(Segment::Cubic(
                transform.MapPoint(&a),
                transform.MapPoint(&b),
                transform.MapPoint(&p),
            ));
        }
        true
    }
}
