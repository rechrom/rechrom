#![allow(non_snake_case)]

// Painter family: svg. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;

use layout::values::NodeKind;
use paint_artifact::PaintRect;
use crate::paint_object::PaintObject;

use crate::paint_context::PaintContext;
use crate::svg_model_object_painter::SVGModelObjectPainter;

/// The container-specific tail of Blink's SVGContainerPainter.
///
/// Source: core/paint/svg_container_painter.h:15-28 and
/// core/paint/svg_container_painter.cc:148-152. Transform, effect and child
/// traversal scopes are shared with the translated retained paint walk, while
/// the container keeps ownership of its content-dependent outline decision.
pub struct SVGContainerPainter;

impl SVGContainerPainter {
    pub fn IsContainer(node: PaintObject<'_, '_>) -> bool {
        node.Fragment()
            .is_some_and(|fragment| Self::IsContainerKind(fragment.paint.SourceKind()))
    }

    /// `IsContainer` for a source kind the caller has read once.
    pub fn IsContainerKind(kind: NodeKind) -> bool {
        matches!(
            kind,
            NodeKind::kSvgGroup | NodeKind::kSvgResourceMarker | NodeKind::kSvgViewportContainer
        )
    }

    /// `layout_svg_container.StyleRef().HasReferenceFilter()` over the
    /// container's live style (computed_style.h HasReferenceFilter,
    /// filter_operations.cc).
    fn HasReferenceFilter(node: PaintObject<'_, '_>) -> bool {
        node.Style().HasReferenceFilter()
    }

    /// Source: core/paint/svg_container_painter.cc:36-90 and
    /// scoped_svg_paint_state.cc:186-209.
    pub fn ShouldPaintSubtree(node: PaintObject<'_, '_>) -> bool {
        debug_assert!(Self::IsContainer(node));
        let fragment = node
            .Fragment()
            .expect("SVG container must own a fragment");
        if fragment.paint.SvgViewBoxIsEmpty() {
            return false;
        }

        // SvgFilterPaintsForHiddenContent is stable in this Chromium revision:
        // an empty container paints only when its reference filter still needs
        // a property-bearing chunk.
        if node.Children().is_empty() && !Self::HasReferenceFilter(node) {
            return false;
        }

        if fragment.paint.IsSVGHiddenContainer()
            || fragment
                .paint
                .SVGDescendantMayHaveTransformRelatedOperations()
            || !SVGModelObjectPainter::CanUseCullRect(node)
        {
            return true;
        }
        let (Some(cull_rect), Some(visual_rect)) =
            (node.self_cull_rect(), SVGModelObjectPainter::VisualRect(node))
        else {
            return true;
        };
        // ComputeFragmentCullRect stores the inverse-mapped cull in the
        // container's LocalBorderBoxProperties space. VisualRect is already
        // expressed in that same local space, matching Chromium's
        // IntersectsTransformed(LocalToSVGParentTransform, local visual rect)
        // after the property-tree mapping has been consumed by PrePaint.
        Intersects(visual_rect, cull_rect)
    }

    /// Source: core/paint/svg_container_painter.cc:111-117.
    pub fn NeedsReferenceFilterChunk(node: PaintObject<'_, '_>) -> bool {
        Self::IsContainer(node) && Self::HasReferenceFilter(node)
    }

    pub fn PaintOutlineAfterEffects<'n, 'f, 'c, 'o>(
        node: PaintObject<'n, 'f>,
        context: &'c RefCell<PaintContext<'o>>,
    ) {
        // SVGContainerPainter::Paint only paints an outline if the container
        // has content. This decision is outside ScopedSVGPaintState, after the
        // mask/effect lifetime and while the SVG transform remains active.
        if !node.Children().is_empty() {
            SVGModelObjectPainter::PaintOutline(node, context);
        }
    }
}

fn Intersects(a: PaintRect, b: PaintRect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pre_paint_tree_walk::PaintTreeNode;
    use crate::paint_engine::DisplayItemType;
    use crate::PaintRecording;
    use layout::result::FragmentPaintData;
    use paint_input_types::FragmentPaintRect;
    use paint_input_types::layout_input::{BorderLineStyle, Offset, Size};
    use paint_input_types::layout_input_types::Color;
    use paint_input_types::paint_input::{PaintFilterOperation, PaintFilterType};
    use paint_artifact::PaintRect;

    fn container() -> PaintTreeNode<'static> {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.source_kind = NodeKind::kSvgGroup;
        fragment.paint.ink_overflow = Some(FragmentPaintRect {
            size: Size {
                width: 10.0,
                height: 10.0,
            },
            ..FragmentPaintRect::default()
        });
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node
    }

    #[test]
    fn container_identity_does_not_capture_shapes() {
        let mut node = container();
        assert!(SVGContainerPainter::IsContainer(crate::paint_object::PaintObject::Fixture(&node)));
        node.fragment.as_mut().unwrap().paint.source_kind = NodeKind::kSvgShape;
        assert!(!SVGContainerPainter::IsContainer(crate::paint_object::PaintObject::Fixture(&node)));
    }

    #[test]
    #[ignore = "TODO(LC2): needs a fixture with a live ComputedStyle (DOM builder)"]
    fn container_outline_requires_a_child() {
        let mut node = container();
        let fragment = node.fragment.as_mut().unwrap();
        fragment.paint.style.outline_width = 1.0;
        fragment.paint.style.outline_style = BorderLineStyle::kSolid;
        fragment.paint.style.outline_color = Color {
            alpha: 1.0,
            ..Color::default()
        };
        node.outline_rects.push(PaintRect {
            width: 10.0,
            height: 10.0,
            ..PaintRect::default()
        });

        let mut empty_output = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut empty_output));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            SVGContainerPainter::PaintOutlineAfterEffects(crate::paint_object::PaintObject::Fixture(&node), &context);
            context.borrow_mut().Finish();
        }
        assert!(!empty_output
            .items
            .iter()
            .any(|item| item.r#type == DisplayItemType::kStrokeRect));

        node.children.push(Box::new(PaintTreeNode::default()));
        let mut populated_output = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut populated_output));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            SVGContainerPainter::PaintOutlineAfterEffects(crate::paint_object::PaintObject::Fixture(&node), &context);
            context.borrow_mut().Finish();
        }
        assert!(populated_output
            .items
            .iter()
            .any(|item| item.r#type == DisplayItemType::kStrokeRect));
    }

    #[test]
    #[ignore = "TODO(LC2): needs a fixture with a live ComputedStyle (DOM builder)"]
    fn empty_view_box_and_empty_content_skip_the_container() {
        let mut node = container();
        node.fragment.as_mut().unwrap().paint.svg_view_box_is_empty = true;
        node.children.push(Box::new(PaintTreeNode::default()));
        assert!(!SVGContainerPainter::ShouldPaintSubtree(crate::paint_object::PaintObject::Fixture(&node)));

        node.fragment.as_mut().unwrap().paint.svg_view_box_is_empty = false;
        node.children.clear();
        assert!(!SVGContainerPainter::ShouldPaintSubtree(crate::paint_object::PaintObject::Fixture(&node)));

        node.fragment
            .as_mut()
            .unwrap()
            .paint
            .style
            .filters
            .push(PaintFilterOperation {
                r#type: PaintFilterType::kReference,
                ..PaintFilterOperation::default()
            });
        assert!(SVGContainerPainter::ShouldPaintSubtree(crate::paint_object::PaintObject::Fixture(&node)));
        assert!(SVGContainerPainter::NeedsReferenceFilterChunk(crate::paint_object::PaintObject::Fixture(&node)));
    }

    #[test]
    #[ignore = "TODO(LC2): needs a fixture with a live ComputedStyle (DOM builder)"]
    fn finite_cull_is_disabled_by_source_transform_aggregate() {
        let mut node = container();
        node.children.push(Box::new(PaintTreeNode::default()));
        node.self_cull_rect = Some(PaintRect {
            x: 100.0,
            y: 100.0,
            width: 20.0,
            height: 20.0,
        });
        node.fragment.as_mut().unwrap().paint.ink_overflow = Some(FragmentPaintRect {
            offset: Offset::default(),
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        });
        assert!(!SVGContainerPainter::ShouldPaintSubtree(crate::paint_object::PaintObject::Fixture(&node)));

        node.fragment
            .as_mut()
            .unwrap()
            .paint
            .svg_descendant_may_have_transform_related_operations = true;
        assert!(SVGContainerPainter::ShouldPaintSubtree(crate::paint_object::PaintObject::Fixture(&node)));
    }
}
