#![allow(non_snake_case)]

// Painter family: svg. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;

use paint_input_types::layout_input::{Offset, Size};
use paint_input_types::FragmentPaintRect;
use paint_artifact::PaintRect;
use prepaint::object_paint_properties::ObjectPaintPropertySlot;
use crate::paint_object::PaintObject;

use crate::display_item_id::DisplayItemIdType;
use crate::drawing_recorder::DrawingRecorder;
use crate::paint_context::PaintContext;
use crate::paint_engine::PaintHitTestOpaqueness;
use crate::paint_info::PaintInfo;
use crate::svg_object_painter::{
    HasPaintUrl, IsVisible, ResolvePaintColor, StrokeMiterLimit, StrokeThickness,
};
use crate::PaintPhase;

/// Source: fragment_data.h:32-38 `FragmentData::PaintOffset()`, read from
/// the occurrence's PrePaint FragmentData as Chromium's SVG painters read
/// `PaintOffset()` / `FirstFragment().PaintOffset()`, in the flat replay
/// space every paint_record op uses (PaintObject::FlatPaintOffset, the
/// same value the box painters record with).
pub fn SVGPaintOffset(node: PaintObject<'_, '_>) -> Offset {
    node.FlatPaintOffset()
}

/// Source: scoped_svg_paint_state.cc:102-139 and svg_mask_painter.cc:239-245:
/// whether `FirstFragment().PaintProperties()->Mask()` exists. Fixture nodes
/// without FragmentData keep the node's `applies_mask`.
pub fn SVGHasMaskProperty(node: PaintObject<'_, '_>) -> bool {
    node.FragmentData().map_or(node.applies_mask(), |data| {
        data.HasPropertySlot(ObjectPaintPropertySlot::Mask)
    })
}

/// Shared SVG model-object paint operations.
///
/// Source: core/paint/svg_model_object_painter.h:16-42 and
/// core/paint/svg_model_object_painter.cc:15-27,55-71.
pub struct SVGModelObjectPainter;

impl SVGModelObjectPainter {
    /// Source: svg_model_object_painter.cc SVGModelObjectPainter::
    /// CanUseCullRect(const ComputedStyle&), over the object's live style.
    pub fn CanUseCullRect(node: PaintObject<'_, '_>) -> bool {
        let style = node.Style();
        // We do not apply cull rect optimizations across transforms for two
        // reasons: 1) Performance: We can optimize transform changes by not
        // repainting. 2) Complexity: Difficulty updating clips when ancestor
        // transforms change. For these reasons, we do not cull painting if
        // there is a transform.
        if style.HasTransform() {
            return false;
        }
        // If the filter "moves pixels" we may require input from outside the
        // cull rect.
        if style.HasFilter() && style.Filter().HasFilterThatMovesPixels() {
            return false;
        }
        true
    }

    /// Chromium VisualRectInLocalSVGCoordinates projected through the existing
    /// physical-fragment boundary. An absent source overflow remains unknown;
    /// callers must not substitute the frame rect for culling.
    pub fn VisualRect(node: PaintObject<'_, '_>) -> Option<PaintRect> {
        let fragment = node.Fragment()?;
        let paint_offset = SVGPaintOffset(node);
        if let Some(rect) = fragment.paint.SvgVisualRect() {
            return Some(PaintRect {
                x: paint_offset.x + rect.offset.x,
                y: paint_offset.y + rect.offset.y,
                width: rect.size.width,
                height: rect.size.height,
            });
        }
        // LayoutSVGModelObject::VisualRectInLocalSVGCoordinates() returns the
        // decorated bounding box, not the anonymous NG box's (often empty)
        // ink overflow. Keep that source distinction for translated shapes
        // even when the Layout paint-geometry query was unavailable.
        // Chromium: layout_svg_model_object.h:48-52 and
        // layout_svg_shape.cc:353-400.
        if let Some(shape) = fragment.paint.SvgShape().map(|shape| &**shape) {
            let style = node.Style();
            // The stroke paint server is a resolved SVG resource (phase LD);
            // the paint itself is read from the live style.
            let has_stroke = fragment.DocumentStyleResources().stroke_server.is_some()
                || HasPaintUrl(style, false)
                || ResolvePaintColor(style, false).is_some_and(|stroke| stroke.alpha > 0.0);
            let stroke_width = StrokeThickness(style);
            let outset = if has_stroke && stroke_width > 0.0 {
                // The exact stroked path remains in the raster record. This
                // conservative miter extent is only the DrawingRecorder/cull
                // bound and therefore cannot alter the rendered geometry.
                stroke_width * 0.5 * StrokeMiterLimit(style).max(1.0)
            } else {
                0.0
            };
            return Some(PaintRect {
                x: paint_offset.x + shape.bounds_offset.x - outset,
                y: paint_offset.y + shape.bounds_offset.y - outset,
                width: shape.bounds_width + outset * 2.0,
                height: shape.bounds_height + outset * 2.0,
            });
        }
        // The painted box fragment's or item's InkOverflowRect()
        // (physical_box_fragment.h, fragment_item.h), borrowed through the
        // cursor.
        let ink_overflow = node.SourceCursor().and_then(|cursor| {
            cursor
                .InkOverflowRect()
                .or_else(|| cursor.ContentsInkOverflowRect())
                .or_else(|| cursor.SelfInkOverflowRect())
        });
        let rect = ink_overflow
            .map(|rect| FragmentPaintRect {
                offset: Offset {
                    x: rect.offset.left.ToDouble(),
                    y: rect.offset.top.ToDouble(),
                },
                size: Size {
                    width: rect.size.width.ToDouble(),
                    height: rect.size.height.ToDouble(),
                },
            })
            // Rechrom's source SVG shape object is a LayoutBlockFlow.  Its
            // LayoutBox::SelfVisualOverflowRect() is exported separately from
            // PhysicalFragment ink overflow and is the retained source value
            // corresponding to LayoutSVGModelObject::DecoratedBoundingBox().
            // Do not substitute the fragment frame when neither exists.
            .or_else(|| fragment.ViewBoxSelfVisualOverflow())?;
        Some(PaintRect {
            x: paint_offset.x + rect.offset.x,
            y: paint_offset.y + rect.offset.y,
            width: rect.size.width,
            height: rect.size.height,
        })
    }

    /// Source: svg_model_object_painter.cc:29-40 and
    /// object_painter.cc:142-178. SVG children are always mixed when visible
    /// because fill/stroke hit rules cannot prove the whole visual rect opaque.
    pub fn RecordHitTestData(
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        paint_info: &PaintInfo<'_, '_>,
    ) {
        let fragment = node
            .Fragment()
            .expect("SVG hit-test object must own a fragment");
        debug_assert!(fragment.paint.IsSVGChild());
        debug_assert_eq!(paint_info.phase, PaintPhase::kForeground);
        // ObjectPainter::RecordHitTestData skips an object whose
        // `StyleRef().Visibility()` is not visible (object_painter.cc).
        if paint_info.ShouldOmitCompositingInfo() || !IsVisible(node.Style()) {
            return;
        }
        let Some(rect) = Self::VisualRect(node) else {
            return;
        };
        let opaqueness = if fragment.paint.VisibleToHitTesting() {
            PaintHitTestOpaqueness::Mixed
        } else {
            PaintHitTestOpaqueness::Transparent
        };
        context
            .borrow_mut()
            .RecordHitTestData(node, node.EnclosingRect(rect), opaqueness);
    }

    /// Source: svg_model_object_painter.cc:40-53. The DOM Element relation is
    /// resolved by Layout; Paint receives only the optional non-null crop ID.
    pub fn RecordRegionCaptureData(node: PaintObject<'_, '_>, context: &RefCell<PaintContext<'_>>) {
        let fragment = node
            .Fragment()
            .expect("SVG region-capture object must own a fragment");
        let Some(crop_id) = fragment.paint.RegionCaptureCropId() else {
            return;
        };
        let Some(rect) = Self::VisualRect(node) else {
            return;
        };
        context
            .borrow_mut()
            .RecordRegionCaptureData(node, crop_id, node.EnclosingRect(rect));
    }

    /// Source: svg_model_object_painter.cc:55-71.
    pub fn PaintOutline<'n, 'f, 'c, 'o>(
        node: PaintObject<'n, 'f>,
        context: &'c RefCell<PaintContext<'o>>,
    ) {
        // BoxFragmentPainter::PaintSVGOutline, a box-family painter.
        let paint_svg_outline = context.borrow().Painters().paint_svg_outline;
        paint_svg_outline(node, context);
    }
}

/// Source: svg_model_object_painter.h:44-75.
///
/// SVG children use Layout's source visual overflow as the DrawingRecorder
/// bounds. Containers are excluded because they record effects around child
/// painters and compute their bounds at that scope instead.
pub struct SVGDrawingRecorder<'c, 'o> {
    _recorder: DrawingRecorder<'c, PaintContext<'o>>,
}

impl<'c, 'o> SVGDrawingRecorder<'c, 'o> {
    pub fn new(
        context: &'c RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) -> Self {
        let fragment = node
            .Fragment()
            .expect("SVG drawing owner must have a fragment");
        if !matches!(
            fragment.paint.SourceKind(),
            layout::values::NodeKind::kSvgShape
                | layout::values::NodeKind::kSvgText
                | layout::values::NodeKind::kSvgInline
                | layout::values::NodeKind::kSvgTSpan
                | layout::values::NodeKind::kSvgTextPath
        ) {
            panic!("SVGDrawingRecorder requires a non-container SVG child");
        }
        let visual_rect = SVGModelObjectPainter::VisualRect(node).unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "source SVG visual rect required by SVGDrawingRecorder",
            ))
        });
        Self {
            _recorder: DrawingRecorder::new(
                context,
                node,
                item_type,
                node.EnclosingRect(visual_rect),
            ),
        }
    }

    pub fn for_phase(
        context: &'c RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        phase: PaintPhase,
    ) -> Self {
        Self::new(
            context,
            node,
            DisplayItemIdType::PaintPhaseToDrawingType(phase),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pre_paint_tree_walk::PaintTreeNode;
    use layout::result::FragmentPaintData;
    use paint_input_types::paint_input::{PaintFilterOperation, PaintFilterType};

    fn node() -> PaintTreeNode<'static> {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node
    }

    #[test]
    #[ignore = "TODO(LC2): needs a fixture with a live ComputedStyle and cursor (DOM builder)"]
    fn transforms_and_pixel_moving_filters_disable_svg_culling() {
        let mut node = node();
        assert!(SVGModelObjectPainter::CanUseCullRect(crate::paint_object::PaintObject::Fixture(&node)));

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
        assert!(!SVGModelObjectPainter::CanUseCullRect(crate::paint_object::PaintObject::Fixture(&node)));
    }

    #[test]
    #[ignore = "TODO(LC2): needs a fixture with a live ComputedStyle and cursor (DOM builder)"]
    fn svg_drawing_recorder_uses_source_visual_overflow() {
        use crate::PaintRecording;
        use paint_input_types::FragmentPaintRect;
        use layout::values::NodeKind;
        use paint_input_types::layout_input::{Offset, Size};

        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.source_kind = NodeKind::kSvgShape;
        fragment.paint.self_ink_overflow = Some(FragmentPaintRect {
            offset: Offset { x: -1.25, y: 2.5 },
            size: Size {
                width: 10.5,
                height: 20.25,
            },
        });
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut output = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut output));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let _recorder = SVGDrawingRecorder::for_phase(&context, crate::paint_object::PaintObject::Fixture(&node), PaintPhase::kForeground);
        }
        assert_eq!(output.display_items.get(&crate::artifact_access::artifact_access()).len(), 1);
        assert_eq!(
            output.display_items.get(&crate::artifact_access::artifact_access())[0].visual_rect,
            PaintRect {
                x: -2.0,
                y: 2.0,
                width: 12.0,
                height: 21.0,
            }
        );
    }

    #[test]
    fn svg_visual_rect_uses_source_layout_box_visual_overflow_when_ink_is_unset() {
        use paint_input_types::FragmentPaintRect;
        use paint_input_types::layout_input::{Offset, Size};

        let mut fragment = FragmentPaintData::default();
        fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            offset: Offset { x: -2.0, y: 3.0 },
            size: Size {
                width: 14.0,
                height: 9.0,
            },
        });
        let mut node = PaintTreeNode::default();
        node.paint_offset = Offset { x: 5.0, y: 7.0 };
        node.SetOwnedFragmentForTesting(&fragment);

        assert_eq!(
            SVGModelObjectPainter::VisualRect(crate::paint_object::PaintObject::Fixture(&node)),
            Some(PaintRect {
                x: 3.0,
                y: 10.0,
                width: 14.0,
                height: 9.0,
            })
        );
    }
}
