/*
 * Copyright (C) 2006, 2007 Eric Seidel <eric@webkit.org>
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
//! Blink platform/graphics/path_traversal_state.cc. Normalized path segments
//! share a single running distance and, for point queries, a requested length.
#![allow(non_snake_case)]

use gfx::PointF;

// Source: path_traversal_state.cc:27-40,78-123.
fn MidPoint(a: PointF, b: PointF) -> PointF {
    PointF::new((a.x() + b.x()) / 2., (a.y() + b.y()) / 2.)
}

#[derive(Clone, Copy)]
struct CubicBezier {
    start: PointF,
    control1: PointF,
    control2: PointF,
    end: PointF,
    split_depth: u16,
}

impl CubicBezier {
    fn MagnitudeSquared(&self) -> f64 {
        let dot = |p: PointF| p.OffsetFromOrigin().LengthSquared();
        (dot(self.start) + dot(self.control1) + dot(self.control2) + dot(self.end)) / 16.
    }

    fn ApproximateDistance(&self) -> f32 {
        (self.control1 - self.start).Length()
            + (self.control2 - self.control1).Length()
            + (self.end - self.control2).Length()
    }

    fn Split(&self) -> (Self, Self) {
        let center = MidPoint(self.control1, self.control2);
        let l1 = MidPoint(self.start, self.control1);
        let l2 = MidPoint(l1, center);
        let r2 = MidPoint(self.control2, self.end);
        let r1 = MidPoint(r2, center);
        let middle = MidPoint(l2, r1);
        let split_depth = self.split_depth + 1;
        (
            Self {
                start: self.start,
                control1: l1,
                control2: l2,
                end: middle,
                split_depth,
            },
            Self {
                start: middle,
                control1: r1,
                control2: r2,
                end: self.end,
                split_depth,
            },
        )
    }
}

#[derive(Default)]
pub struct PathTraversalState {
    desired_length: Option<f32>,
    total_length: f32,
    start: PointF,
    previous: PointF,
    current: PointF,
}

impl PathTraversalState {
    pub fn new(desired_length: Option<f32>) -> Self {
        Self {
            desired_length,
            ..Self::default()
        }
    }

    pub fn TotalLength(&self) -> f32 {
        self.total_length
    }

    pub fn Current(&self) -> PointF {
        self.current
    }

    // Source: path_traversal_state.cc:125-172. The relative tolerance uses
    // the original curve's magnitude, including for both halves of a split.
    fn CurveLength(&mut self, mut curve: CubicBezier) -> f32 {
        const SPLIT_DEPTH_LIMIT: u16 = 20;
        const TOLERANCE_SQUARED: f64 = 1.0e-16;
        let scale = curve.MagnitudeSquared();
        if scale < TOLERANCE_SQUARED {
            return 0.;
        }
        let mut stack = Vec::new();
        let mut total = 0.;
        loop {
            let length = curve.ApproximateDistance();
            let discrepancy = f64::from(length - (curve.end - curve.start).Length());
            if discrepancy * discrepancy / scale > TOLERANCE_SQUARED
                && curve.split_depth < SPLIT_DEPTH_LIMIT
            {
                let (left, right) = curve.Split();
                stack.push(right);
                curve = left;
                continue;
            }
            total += length;
            if let Some(desired) = self.desired_length {
                self.previous = curve.start;
                self.current = curve.end;
                if self.total_length + total > desired {
                    break;
                }
            }
            let Some(next) = stack.pop() else { break };
            curve = next;
        }
        total
    }

    // Source: path_traversal_state.cc:174-221. Each method reports whether
    // the point query ended with this segment.
    pub fn MoveTo(&mut self, point: PointF) -> bool {
        self.current = point;
        self.start = point;
        self.ProcessSegment()
    }

    pub fn LineTo(&mut self, point: PointF) -> bool {
        self.total_length += (point - self.current).Length();
        self.current = point;
        self.ProcessSegment()
    }

    pub fn CloseSubpath(&mut self) -> bool {
        self.LineTo(self.start)
    }

    pub fn CubicBezierTo(&mut self, control1: PointF, control2: PointF, end: PointF) -> bool {
        let length = self.CurveLength(CubicBezier {
            start: self.current,
            control1,
            control2,
            end,
            split_depth: 0,
        });
        self.total_length += length;
        if self.desired_length.is_none() {
            self.current = end;
        }
        self.ProcessSegment()
    }

    fn ProcessSegment(&mut self) -> bool {
        if let Some(desired) = self.desired_length {
            if self.total_length >= desired {
                let slope = (self.current - self.previous).SlopeAngleRadians();
                let offset = desired - self.total_length;
                self.current
                    .Offset(offset * slope.cos(), offset * slope.sin());
                return true;
            }
        }
        self.previous = self.current;
        false
    }
}
