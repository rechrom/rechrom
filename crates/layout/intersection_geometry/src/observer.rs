use crate::bounds::{object_to_view, root_rect, target_rect, Relationship, RootAndTarget};
use crate::clip::{clip_through_frames, clip_to_root};
use crate::scroll::min_scroll_delta;
use intersection_observer::{
    geometry_flags as F, ApplyMargin, CachedRects, IntersectionGeometry,
    IntersectionObserverParams, RequiredIntersectionMechanism as Required, RootGeometry,
};
use layout_base::layout_engine::{ILayoutIntersectionEngine, LayoutRead, NativeIntersectionRoot};

/// Geometry and cache policy for a single synchronous observer query.
/// Blink core/intersection_observer/intersection_geometry.cc:276-309.
pub struct LayoutIntersectionEngine;

impl ILayoutIntersectionEngine for LayoutIntersectionEngine {
    /// DOM validates connection/display-lock and explicit-root frame identity
    /// before this synchronous resident query. No lifecycle is triggered here.
    fn ComputeIntersectionGeometryForNode(
        &self,
        pass: LayoutRead<'_>,
        target_id: u64,
        root_node: Option<NativeIntersectionRoot>,
        standardized_browser_zoom: bool,
        frame_occlusion: intersection_observer::OcclusionState,
        params: &IntersectionObserverParams,
        flags: u32,
        root_geometry: &mut Option<RootGeometry>,
        cache: &mut CachedRects,
    ) -> Result<IntersectionGeometry, Required> {
        let mut result = IntersectionGeometry {
            should_report_root_bounds: flags & F::REPORT_ROOT_BOUNDS != 0,
            ..Default::default()
        };
        let Some(tree) = pass.Tree() else {
            cache.valid = false;
            return Ok(result);
        };
        let Some(target) = tree.GetLayoutObjectForNode(target_id) else {
            cache.valid = false;
            return Ok(result);
        };
        if !(target.IsBoxModelObject() || target.IsText() || target.IsSVG())
            || tree.Root().FrameViewNeedsLayout()
        {
            cache.valid = false;
            return Ok(result);
        }
        let mut frames = None;
        let root = match root_node {
            Some(NativeIntersectionRoot::ImplicitFrame(ancestors)) => {
                frames = Some(ancestors);
                tree.Root()
            }
            None | Some(NativeIntersectionRoot::Document) => tree.Root(),
            Some(NativeIntersectionRoot::Element(id)) => {
                let Some(root) = tree.GetLayoutObjectForNode(id) else {
                    cache.valid = false;
                    return Ok(result);
                };
                root
            }
        };
        let honor = flags & F::REPORT_ROOT_BOUNDS != 0;
        let root_margin = if honor { params.RootMargin() } else { &[] };
        let target_margin = if honor { params.TargetMargin() } else { &[] };
        let scroll_margin = if honor {
            params.scroll_margin.as_slice()
        } else {
            &[]
        };
        let relation = RootAndTarget::new(root, target, !scroll_margin.is_empty());
        let was_valid = cache.valid;
        cache.valid = false;
        if relation.relationship == Relationship::Invalid {
            return Ok(result);
        }
        // Clip-path, mask and filter ancestors are mapped by ApplyClip's
        // LayoutObject::MapToVisualRectInAncestorSpace, as in
        // intersection_geometry.cc:763-792. Chromium sets kUseGeometryMapper
        // only when CanUseGeometryMapper (cc:493-504: paint properties clean);
        // otherwise, as at this Layout boundary, which cannot reach PrePaint's
        // FragmentData property states, it runs the TransformState slow path
        // (layout_object.cc:2615-2633): filters inflate the rect
        // (LayoutBox::InflateVisualRectForFilter), CSS clip and overflow clips
        // apply (LayoutBox::ApplyBoxClips), and clip-path and mask do not clip.
        let use_cache = frames.is_none()
            && was_valid
            && relation.intermediate_scrollers.is_empty()
            && flags & F::SCROLL_AND_VISIBILITY_ONLY != 0
            && matches!(
                relation.relationship,
                Relationship::NotScrollable | Relationship::ScrollableByRootOnly
            );
        if root_geometry.is_none() {
            let geometry = |root: &layout_base::internal::layout_object::LayoutObject| {
                let pre = root_rect(root);
                let mut g = RootGeometry {
                    zoom: if root.IsBox() {
                        root.StyleRef().EffectiveZoom()
                    } else {
                        1.0
                    },
                    pre_margin_local_root_rect: pre,
                    local_root_rect: pre,
                    root_to_view_transform: if root.IsBox() {
                        object_to_view(root)
                    } else {
                        gfx::Transform::default()
                    },
                };
                g.UpdateMargin(root_margin);
                g
            };
            // GetRootLayoutObject, intersection_geometry.cc:348-366. Percent
            // margins are relative to LocalFrameRoot even for nested targets.
            if let Some(frames) = frames {
                frames.VisitOwners(|tree, _, outermost| {
                    if outermost {
                        *root_geometry = Some(geometry(tree.Root()));
                    }
                    true
                });
            } else {
                *root_geometry = Some(geometry(root));
            }
        }
        let Some(root_geometry) = root_geometry.as_ref() else {
            return Ok(result);
        };
        result.did_compute_geometry = true;
        assert!(
            !params.thresholds.is_empty(),
            "source requires at least one threshold"
        );
        let (local_target, pre_margin_empty, mut unclipped) = if use_cache {
            (
                cache.local_target_rect,
                cache.pre_margin_target_rect_is_empty,
                cache.unscrolled_unclipped_intersection_rect,
            )
        } else {
            let mut target_rect = target_rect(target, flags)?;
            let empty = target_rect.IsEmpty();
            ApplyMargin(
                &mut target_rect,
                target_margin,
                root_geometry.zoom,
                root_geometry.pre_margin_local_root_rect.size(),
            );
            (target_rect, empty, target_rect)
        };
        cache.local_target_rect = local_target;
        cache.pre_margin_target_rect_is_empty = pre_margin_empty;
        result.root_rect = root_geometry.local_root_rect;
        let mut projection = None;
        let intersects = if let Some(frames) = frames {
            projection = clip_through_frames(
                frames,
                &relation,
                result.root_rect,
                &mut unclipped,
                &mut result.intersection_rect,
                scroll_margin,
                cache,
                flags,
            )?;
            projection.is_some()
        } else {
            clip_to_root(
                &relation,
                result.root_rect,
                &mut unclipped,
                &mut result.intersection_rect,
                scroll_margin,
                use_cache,
                cache,
                flags,
            )?
        };
        let target_transform = object_to_view(target);
        result.target_rect = target_transform.MapRect(local_target);
        if intersects {
            if root_node.is_some() && frames.is_none() {
                result.intersection_rect = root_geometry
                    .root_to_view_transform
                    .MapRect(result.intersection_rect);
                // Source cc:632-636 maps its existing output rect here.
                unclipped = root_geometry
                    .root_to_view_transform
                    .MapRect(gfx::RectF::default());
            }
            // Map the clipped root-space rect into the target document,
            // intersection_geometry.cc:600-619.
            else {
                let matrix = projection.unwrap_or_else(|| object_to_view(tree.Root()));
                result.intersection_rect = matrix
                    .ProjectQuad(gfx::QuadF::from(result.intersection_rect))
                    .BoundingBox();
                unclipped = matrix
                    .ProjectQuad(gfx::QuadF::from(unclipped))
                    .BoundingBox();
            }
            result.unclipped_intersection_rect = unclipped;
        } else {
            result.intersection_rect = gfx::RectF::default();
            result.unclipped_intersection_rect = unclipped;
        }
        result.root_rect = root_geometry
            .root_to_view_transform
            .MapRect(result.root_rect);
        if intersects {
            let comparison = if flags & F::FRACTION_OF_ROOT != 0 {
                result.root_rect
            } else {
                result.target_rect
            };
            let empty_override = flags & F::FRACTION_OF_ROOT == 0 && pre_margin_empty;
            let ratio = if comparison.IsEmpty() || empty_override {
                1.0
            } else {
                let ratio = (result.intersection_rect.width() * result.intersection_rect.height())
                    / (comparison.width() * comparison.height());
                // C++ std::min retains a NaN first operand.
                if 1.0 < ratio {
                    1.0
                } else {
                    ratio
                }
            };
            result.intersection_ratio = f64::from(ratio);
            result.threshold_index = params
                .thresholds
                .iter()
                .take_while(|&&threshold| threshold <= ratio)
                .count();
        }
        if result.IsIntersecting()
            && flags & F::COMPUTE_VISIBILITY != 0
            && frame_occlusion == intersection_observer::OcclusionState::GuaranteedNotOccluded
        {
            // ComputeVisibilityInfo cc:145-156. A truly occluded frame is a
            // computed false result; an unoccluded frame still requires the
            // canonical LocalBorderBoxProperties visual-effect proof before
            // any penetrating hit test. HasDistortingVisualEffects currently
            // has no native provider, so never call its panic placeholder.
            if target.CanvasDrawElementEnabledForLayout() && target.IsInCanvasSubtree() {
                result.is_visible = false;
            } else {
                return Err(Required::DistortingVisualEffects);
            }
        }
        // An ancestor frame can move without changing this document's
        // scroll offset (kTargetInSubFrame, intersection_geometry.cc:900).
        cache.min_scroll_delta_to_update = if frames.is_some() {
            [0.0; 2]
        } else {
            min_scroll_delta(
                &result,
                &relation,
                &target_transform,
                &root_geometry.root_to_view_transform,
                &params.thresholds,
                scroll_margin,
                flags,
            )
        };
        cache.valid = true;
        if flags & F::CONVERT_TO_CSS_PIXELS != 0 {
            // AdjustForAbsoluteZoom::GetAbsoluteZoom, h:39-46. The canonical
            // Document runtime/OriginTrial fact controls CSS zoom exclusion.
            let target_zoom = if standardized_browser_zoom {
                pass.LayoutZoomFactor() as f32
            } else {
                target.StyleRef().EffectiveZoom()
            };
            let root_zoom = if frames.is_some() {
                root_geometry.zoom
            } else if standardized_browser_zoom {
                pass.LayoutZoomFactor() as f32
            } else {
                root.StyleRef().EffectiveZoom()
            };
            assert!(
                target_zoom.is_finite()
                    && target_zoom != 0.0
                    && root_zoom.is_finite()
                    && root_zoom != 0.0,
                "source absolute zoom"
            );
            result
                .target_rect
                .Scale(1.0 / target_zoom, 1.0 / target_zoom);
            result
                .intersection_rect
                .Scale(1.0 / target_zoom, 1.0 / target_zoom);
            result.root_rect.Scale(1.0 / root_zoom, 1.0 / root_zoom);
        }
        Ok(result)
    }
}
