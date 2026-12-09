//! cc::Region's SkRegion value (cc/base/region.h holds an SkRegion member).
//! The translated Skia region supplies canonical region operations and
//! allocation; compositor never substitutes a rectangle-list union/difference
//! algorithm for those operations.
use crate::{geometry::Rect, region::Region};
use std::sync::OnceLock;

pub use skia::src::core::SkPath::SkPath;
use skia::src::core::{
    SkRect::SkIRect as SkRegionIRect,
    SkRegion::{Op, RegionIterator as SkRegionIterator, SkRegion as SkRegionStorage},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkIRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}
impl SkIRect {
    pub fn FromRect(rect: Rect) -> Self {
        Self {
            left: rect.x(),
            top: rect.y(),
            right: rect.right(),
            bottom: rect.bottom(),
        }
    }
    pub fn ToRect(self) -> Rect {
        Rect::FromBounds(self.left, self.top, self.right, self.bottom)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkRegionOp {
    Difference,
    Intersect,
    Union,
    XOR,
}

/// The SkRegion value cc::Region wraps (third_party/skia/include/core/SkRegion.h).
#[derive(Clone, Default, PartialEq)]
pub struct SkRegion(SkRegionStorage);

fn sk_region_rect(rect: SkIRect) -> SkRegionIRect {
    SkRegionIRect::make_ltrb(rect.left, rect.top, rect.right, rect.bottom)
}
fn region_rect(rect: SkRegionIRect) -> SkIRect {
    SkIRect {
        left: rect.fLeft,
        top: rect.fTop,
        right: rect.fRight,
        bottom: rect.fBottom,
    }
}
fn region_op(op: SkRegionOp) -> Op {
    match op {
        SkRegionOp::Difference => Op::Difference,
        SkRegionOp::Intersect => Op::Intersect,
        SkRegionOp::Union => Op::Union,
        SkRegionOp::XOR => Op::Xor,
    }
}
/// Borrowed Skia RLE cursor (SkRegion::Iterator); each next projects one
/// current LTRB value.
pub struct RegionRectIterator<'a>(SkRegionIterator<'a>);
impl Iterator for RegionRectIterator<'_> {
    type Item = SkIRect;
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.done() {
            return None;
        }
        let rect = region_rect(*self.0.rect());
        self.0.next();
        Some(rect)
    }
}
impl SkRegion {
    pub fn from_rect(rect: SkIRect) -> Self {
        Self(SkRegionStorage::from_rect(sk_region_rect(rect)))
    }
    /// The NoDestructor empty Region of cc/base/region.cc:55-59.
    pub fn shared_empty_region() -> &'static Region {
        static EMPTY: OnceLock<Region> = OnceLock::new();
        EMPTY.get_or_init(Region::default)
    }
    pub fn translate(&mut self, x: i32, y: i32) {
        SkRegionStorage::translate(&mut self.0, x, y);
    }
    pub fn setEmpty(&mut self) {
        self.0.set_empty();
    }
    pub fn isEmpty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn computeRegionComplexity(&self) -> i32 {
        self.0.compute_region_complexity()
    }
    pub fn getBoundaryPath(&self) -> SkPath {
        self.0.get_boundary_path()
    }
    pub fn contains_point(&self, x: i32, y: i32) -> bool {
        self.0.contains_xy(x, y)
    }
    pub fn contains_rect(&self, rect: SkIRect) -> bool {
        SkRegionStorage::contains_rect(&self.0, &sk_region_rect(rect))
    }
    pub fn contains_region(&self, region: &Self) -> bool {
        self.0.contains_region(&region.0)
    }
    pub fn intersects_rect(&self, rect: SkIRect) -> bool {
        SkRegionStorage::intersects_rect(&self.0, &sk_region_rect(rect))
    }
    pub fn intersects_region(&self, region: &Self) -> bool {
        self.0.intersects_region(&region.0)
    }
    pub fn op_rect(&mut self, rect: SkIRect, op: SkRegionOp) {
        SkRegionStorage::op_rect(&mut self.0, sk_region_rect(rect), region_op(op));
    }
    pub fn op_region(&mut self, region: &Self, op: SkRegionOp) {
        SkRegionStorage::op_region(&mut self.0, &region.0, region_op(op));
    }
    pub fn setRects(&mut self, rects: &[SkIRect]) {
        let rects = rects
            .iter()
            .copied()
            .map(sk_region_rect)
            .collect::<Vec<_>>();
        self.0.set_rects(&rects);
    }
    pub fn getBounds(&self) -> SkIRect {
        region_rect(*self.0.get_bounds())
    }
    pub fn rects(&self) -> RegionRectIterator<'_> {
        RegionRectIterator(SkRegionIterator::new(&self.0))
    }
}
