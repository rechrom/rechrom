// Translation status: complete
// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
// Source: cc/trees/occlusion.h:1-44
// Source: cc/trees/occlusion.cc:1-103
use crate::simple_enclosed_region::SimpleEnclosedRegion;
use compositor_tree::geometry::Rect;

// C2: gfx::Transform facet (one impl on compositor_values::Transform); concrete once OcclusionTracker names the concrete gfx::Transform.
pub trait OcclusionTransform: Clone + Default + PartialEq {
    fn InverseForOcclusion(&self, result: &mut Self) -> bool;
    fn MapEnclosingClippedRect(&self, rect: Rect) -> Rect;
    fn ProjectEnclosingClippedRect(&self, rect: Rect) -> Rect;
    fn OcclusionTransformToString(&self) -> String;
}

pub use compositor_values::sk_matrix::SkMatrix;

// The occlusion facet of the shared gfx::Transform. Moved from
// layerize_commit::transform with that value (coherence: the facet is this
// package's).
impl<R: compositor_values::transform::RoundedRectTransformBackend> OcclusionTransform
    for compositor_values::transform::Transform<R>
{
    fn InverseForOcclusion(&self, result: &mut Self) -> bool {
        self.GetInverse(result)
    }
    fn MapEnclosingClippedRect(&self, rect: Rect) -> Rect {
        compositor_tree::math_util::MathUtil::MapEnclosingClippedRect(self, rect)
    }
    fn ProjectEnclosingClippedRect(&self, rect: Rect) -> Rect {
        compositor_tree::math_util::MathUtil::ProjectEnclosingClippedRect(self, rect)
    }
    fn OcclusionTransformToString(&self) -> String {
        format!("{:?}", self.as_source())
    }
}

// Source: cc/trees/occlusion.h:17-39
// Source: cc/trees/occlusion.cc:13
#[derive(Clone, Default)]
pub struct Occlusion<T: OcclusionTransform> {
    draw_transform_: T,
    occlusion_from_outside_target_: SimpleEnclosedRegion,
    occlusion_from_inside_target_: SimpleEnclosedRegion,
}
impl<T: OcclusionTransform> Occlusion<T> {
    // Source: cc/trees/occlusion.cc:15-21
    pub fn new(
        draw_transform: &T,
        occlusion_from_outside_target: SimpleEnclosedRegion,
        occlusion_from_inside_target: SimpleEnclosedRegion,
    ) -> Self {
        Self {
            draw_transform_: draw_transform.clone(),
            occlusion_from_outside_target_: occlusion_from_outside_target,
            occlusion_from_inside_target_: occlusion_from_inside_target,
        }
    }
    // Source: cc/trees/occlusion.cc:23-27
    pub fn GetOcclusionWithGivenDrawTransform(&self, transform: &T) -> Self {
        Self::new(
            transform,
            self.occlusion_from_outside_target_,
            self.occlusion_from_inside_target_,
        )
    }
    // Source: cc/trees/occlusion.cc:29-32
    pub fn HasOcclusion(&self) -> bool {
        !self.occlusion_from_inside_target_.IsEmpty()
            || !self.occlusion_from_outside_target_.IsEmpty()
    }
    // Source: cc/trees/occlusion.cc:34-44
    pub fn IsOccluded(&self, content_rect: Rect) -> bool {
        if content_rect.IsEmpty() {
            return true;
        }
        if !self.HasOcclusion() {
            return false;
        }
        let unoccluded_rect_in_target_surface = self.GetUnoccludedRectInTargetSurface(content_rect);
        unoccluded_rect_in_target_surface.IsEmpty()
    }
    // Source: cc/trees/occlusion.cc:46-71
    pub fn GetUnoccludedContentRect(&self, content_rect: Rect) -> Rect {
        if content_rect.IsEmpty() {
            return content_rect;
        }
        if !self.HasOcclusion() {
            return content_rect;
        }
        let unoccluded_rect_in_target_surface = self.GetUnoccludedRectInTargetSurface(content_rect);
        if unoccluded_rect_in_target_surface.IsEmpty() {
            return Rect::default();
        }
        let mut inverse_draw_transform = T::default();
        let ok = self
            .draw_transform_
            .InverseForOcclusion(&mut inverse_draw_transform);
        if !ok {
            return content_rect;
        }
        let mut unoccluded_rect =
            inverse_draw_transform.ProjectEnclosingClippedRect(unoccluded_rect_in_target_surface);
        unoccluded_rect.Intersect(content_rect);
        unoccluded_rect
    }
    // Source: cc/trees/occlusion.cc:73-89
    fn GetUnoccludedRectInTargetSurface(&self, content_rect: Rect) -> Rect {
        let mut unoccluded_rect_in_target_surface =
            self.draw_transform_.MapEnclosingClippedRect(content_rect);
        debug_assert!(self.occlusion_from_inside_target_.GetRegionComplexity() <= 1);
        debug_assert!(self.occlusion_from_outside_target_.GetRegionComplexity() <= 1);
        unoccluded_rect_in_target_surface.Subtract(self.occlusion_from_inside_target_.bounds());
        unoccluded_rect_in_target_surface.Subtract(self.occlusion_from_outside_target_.bounds());
        unoccluded_rect_in_target_surface
    }
    // Source: cc/trees/occlusion.cc:91-95
    pub fn IsEqual(&self, other: &Self) -> bool {
        self.draw_transform_ == other.draw_transform_
            && self.occlusion_from_inside_target_ == other.occlusion_from_inside_target_
            && self.occlusion_from_outside_target_ == other.occlusion_from_outside_target_
    }
    // Source: cc/trees/occlusion.cc:97-101
    pub fn ToString(&self) -> String {
        self.draw_transform_.OcclusionTransformToString()
            + "outside("
            + &self.occlusion_from_outside_target_.ToString()
            + ") inside("
            + &self.occlusion_from_inside_target_.ToString()
            + ")"
    }
}
