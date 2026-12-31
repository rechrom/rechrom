//! Minimum scroll delta before an observation needs another geometry update.
use crate::bounds::{Relationship, RootAndTarget};
use intersection_observer::{geometry_flags as F, IntersectionGeometry, MINIMUM_THRESHOLD};

pub(super) fn min_scroll_delta(
    geometry: &IntersectionGeometry,
    relation: &RootAndTarget,
    target_transform: &gfx::Transform,
    root_transform: &gfx::Transform,
    thresholds: &[f32],
    scroll_margin: &[foundation::Length],
    flags: u32,
) -> [f32; 2] {
    if !scroll_margin.is_empty() || flags & F::COMPUTE_VISIBILITY != 0 {
        return [0.0; 2];
    }
    if relation.relationship == Relationship::NotScrollable {
        return [f32::MAX; 2];
    }
    if relation.has_filter && flags & F::RESPECT_FILTERS != 0 {
        return [0.0; 2];
    }
    let translation = |t: &gfx::Transform| t.IsIdentityOrTranslation() && t.rc(2, 3) == 0.0;
    if !translation(target_transform) || !translation(root_transform) {
        return [0.0; 2];
    }
    let root = geometry.root_rect;
    let target = geometry.target_rect;
    if thresholds[0] == 1.0 {
        if flags & F::FRACTION_OF_ROOT != 0 {
            if root.width() > target.width() || root.height() > target.height() {
                return [f32::MAX; 2];
            }
            if target.Contains(&root) && relation.relationship == Relationship::IntermediateClippers
            {
                return [0.0; 2];
            }
        } else {
            if target.width() > root.width() || target.height() > root.height() {
                return [f32::MAX; 2];
            }
            if root.Contains(&target) && relation.relationship == Relationship::IntermediateClippers
            {
                return [0.0; 2];
            }
        }
        return [
            (root.x() - target.x())
                .abs()
                .min((root.right() - target.right()).abs()),
            (root.y() - target.y())
                .abs()
                .min((root.bottom() - target.bottom()).abs()),
        ];
    }
    let mut intersect = root;
    let intersects = intersect.InclusiveIntersect(&target);
    if intersects
        && (thresholds.len() != 1
            || thresholds[0] > MINIMUM_THRESHOLD
            || relation.relationship == Relationship::IntermediateClippers
            || flags & F::FRAME_VIEWPORT != 0)
    {
        return [0.0; 2];
    }
    [
        (root.right() - target.x())
            .abs()
            .min((target.right() - root.x()).abs()),
        (root.bottom() - target.y())
            .abs()
            .min((target.bottom() - root.y()).abs()),
    ]
}
