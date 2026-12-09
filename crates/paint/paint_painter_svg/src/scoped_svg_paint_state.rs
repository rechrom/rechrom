#![allow(non_snake_case)]

// Painter family: svg. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;

use layout::values::NodeKind;
use paint_input_types::layout_input::SvgShapeGeometry;
use crate::paint_object::PaintObject;
use crate::svg_object_painter::IsVisible;

use crate::display_item_id::DisplayItemIdType;
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType};
use paint_artifact::ScopedPaintChunkProperties;
#[allow(unused_imports)]
use paint_painter_base::ObjectPaintChunkProperties;
use crate::paint_info::PaintInfo;
use crate::svg_mask_painter::SVGMaskPainter;
use crate::svg_model_object_painter::SVGHasMaskProperty;
use crate::PaintPhase;

/// The ordinary SVG-child effect lifetime of Blink's ScopedSVGPaintState.
///
/// Source: core/paint/scoped_svg_paint_state.cc:84-100,102-139. Ordinary SVG
/// children apply effects while their SVG painter walks content, then record
/// the mask source before leaving that effect scope. The concrete SVG painter
/// remains responsible for deciding whether content and outline exist. SVG
/// roots and foreignObject use PaintLayerPainter instead.
pub struct ScopedSVGPaintState;

impl ScopedSVGPaintState {
    pub fn OwnsPaintScope(node: PaintObject<'_, '_>) -> bool {
        if node.is_paint_layer() {
            return false;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        Self::OwnsPaintScopeForKind(node, fragment.paint.SourceKind())
    }

    /// `OwnsPaintScope` for a caller that has read the node's source kind
    /// once for its visit (paint_walk's per-phase gate).
    pub fn OwnsPaintScopeForKind(node: PaintObject<'_, '_>, kind: NodeKind) -> bool {
        !node.is_paint_layer()
            && matches!(
            kind,
            NodeKind::kSvgGroup
                | NodeKind::kSvgResourceMarker
                | NodeKind::kSvgText
                | NodeKind::kSvgInline
                | NodeKind::kSvgTSpan
                | NodeKind::kSvgTextPath
                | NodeKind::kSvgShape
                | NodeKind::kSvgViewportContainer
        )
    }

    pub fn PaintsPhase(node: PaintObject<'_, '_>, phase: PaintPhase) -> bool {
        !Self::OwnsPaintScope(node) || phase == PaintPhase::kForeground
    }

    /// `style.Filter().HasReferenceFilter()` of the painted object's live
    /// style (filter_operations.cc), the reference-filter case
    /// ScopedSVGPaintState::ComputePaintBehavior keeps for hidden content.
    fn HasReferenceFilter(node: PaintObject<'_, '_>) -> bool {
        node.Style().HasReferenceFilter()
    }

    /// Source: scoped_svg_paint_state.cc:186-210 and
    /// svg_shape_painter.cc:43-57. Shape emptiness is disabled rendering and
    /// is rejected before paint-behavior selection; visibility-hidden shapes
    /// retain only their reference-filter component.
    pub fn ShouldPaint(node: PaintObject<'_, '_>, paint_info: &PaintInfo<'_, '_>) -> bool {
        if !Self::OwnsPaintScope(node) {
            return true;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        Self::ShouldPaintForKind(node, fragment.paint.SourceKind(), paint_info)
    }

    /// `ShouldPaint` with the node's source kind read once by the caller.
    pub fn ShouldPaintForKind(
        node: PaintObject<'_, '_>,
        kind: NodeKind,
        paint_info: &PaintInfo<'_, '_>,
    ) -> bool {
        if !Self::OwnsPaintScopeForKind(node, kind) || kind != NodeKind::kSvgShape {
            return true;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        let Some(shape) = fragment.paint.SvgShape().map(|shape| &**shape) else {
            return false;
        };
        let empty = if shape.geometry == SvgShapeGeometry::kPath {
            shape.path.is_empty()
        } else {
            shape.bounds_width <= 0.0 || shape.bounds_height <= 0.0
        };
        if empty {
            return false;
        }
        IsVisible(node.Style()) || Self::NeedsReferenceFilterChunk(node, paint_info)
    }

    pub fn PaintsContent(node: PaintObject<'_, '_>) -> bool {
        node.Fragment().is_none_or(|fragment| {
            fragment.paint.SourceKind() != NodeKind::kSvgShape || IsVisible(node.Style())
        })
    }

    pub fn NeedsReferenceFilterChunk(
        node: PaintObject<'_, '_>,
        paint_info: &PaintInfo<'_, '_>,
    ) -> bool {
        paint_info.phase == PaintPhase::kForeground
            && !paint_info.IsRenderingClipPathAsMaskImage()
            && node.Fragment().is_some_and(|fragment| {
                fragment.paint.SourceKind() == NodeKind::kSvgShape
                    && !IsVisible(node.Style())
                    && Self::HasReferenceFilter(node)
            })
    }

    /// `NeedsReferenceFilterChunk` with the node's source kind read once by
    /// the caller.
    pub fn NeedsReferenceFilterChunkForKind(
        node: PaintObject<'_, '_>,
        kind: NodeKind,
        paint_info: &PaintInfo<'_, '_>,
    ) -> bool {
        kind == NodeKind::kSvgShape
            && paint_info.phase == PaintPhase::kForeground
            && !paint_info.IsRenderingClipPathAsMaskImage()
            && node.Fragment().is_some()
            && !IsVisible(node.Style())
            && Self::HasReferenceFilter(node)
    }

    pub fn FinishEffectsAfterContents<'n, 'f, 'c, 'o>(
        node: PaintObject<'n, 'f>,
        context: &'c RefCell<PaintContext<'o>>,
    ) {
        // The mask source is a sibling of the content effect's filter and
        // MaskClip scopes. Close those flat recording scopes before selecting
        // the retained Mask property state, exactly as the PaintLayer path
        // does for CSS boxes.
        {
            let mut context = context.borrow_mut();
            context.EndFilter(node);
            context.EndCssClip(node);
            context.EndMaskClip(node);
        }
        if SVGHasMaskProperty(node) {
            let _mask_properties = ScopedPaintChunkProperties::mask_with_type(
                context,
                node,
                DisplayItemIdType::kSVGMask,
            );
            // The mask chunk paints under the Mask effect node, whose kDstIn
            // composites it over the isolated content (svg_mask_painter.cc
            // ScopedPaintChunkProperties over ObjectPaintProperties::Mask;
            // PaintChunksToCcLayer::StartEffect turns that effect into a
            // DstIn saveLayer). The flat replay stream carries the same
            // effect boundary as a state-only scope outside the mask drawing,
            // as BeginEffects does for the content Effect, so a recording
            // replayed as one PaintRecord (an SVG image document,
            // svg_image.cc PaintRecordForCurrentFrame) composites the mask
            // instead of painting the mask plane over the content.
            let wrap = !node.mask_layers().is_empty();
            let node_id = node.Fragment().map_or(0, |fragment| fragment.ViewNodeId());
            if wrap {
                context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSaveLayerDstIn,
                        phase: PaintPhase::kForeground,
                        node_id,
                        ..DisplayItem::default()
                    },
                    node,
                );
            }
            SVGMaskPainter::Paint(node, context);
            if wrap {
                context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase: PaintPhase::kForeground,
                        node_id,
                        ..DisplayItem::default()
                    },
                    node,
                );
            }
        }
        context.borrow_mut().EndEffectsAfterFilter(node);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pre_paint_tree_walk::PaintTreeNode;
    use crate::paint_engine::DisplayItemType;
    use crate::PaintRecording;
    use layout::result::FragmentPaintData;
    use paint_input_types::FragmentPaintRect;
    use paint_input_types::layout_input::{BorderLineStyle, Size};
    use paint_input_types::layout_input_types::Color;
    use paint_artifact::{DisplayMaskLayer, PaintRect};
    use paint_input_types::paint_input::PaintFilterType;

    // The painters read `PaintObject::Style()`, which a hand-built fixture
    // without a live ComputedStyle cannot answer.
    #[test]
    #[ignore = "TODO(LC2): needs a fixture with a live ComputedStyle (DOM builder)"]
    fn no_layer_svg_mask_uses_svg_mask_identity_after_content_effects() {
        let mut fragment = FragmentPaintData::default();
        fragment.node_id = 7;
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.source_kind = NodeKind::kSvgShape;
        fragment.paint.display_item_client_id = 19;
        fragment.paint.ink_overflow = Some(FragmentPaintRect {
            size: Size {
                width: 10.0,
                height: 10.0,
            },
            ..FragmentPaintRect::default()
        });

        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.applies_mask = true;
        node.mask_layers.push(DisplayMaskLayer {
            clip_rect: PaintRect {
                width: 20.0,
                height: 20.0,
                ..PaintRect::default()
            },
            ..DisplayMaskLayer::default()
        });
        node.mask_properties = Some(Default::default());
        node.outline_rects.push(PaintRect {
            width: 10.0,
            height: 10.0,
            ..PaintRect::default()
        });

        assert!(ScopedSVGPaintState::OwnsPaintScope(crate::paint_object::PaintObject::Fixture(&node)));
        assert!(ScopedSVGPaintState::PaintsPhase(
            crate::paint_object::PaintObject::Fixture(&node),
            PaintPhase::kForeground
        ));
        assert!(!ScopedSVGPaintState::PaintsPhase(
            crate::paint_object::PaintObject::Fixture(&node),
            PaintPhase::kOutline
        ));
        assert!(!node.is_paint_layer);

        let mut output = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut output));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            context.borrow_mut().BeginNode(crate::paint_object::PaintObject::Fixture(&node));
            context.borrow_mut().EndEscapableGeometry(crate::paint_object::PaintObject::Fixture(&node));
            ScopedSVGPaintState::FinishEffectsAfterContents(crate::paint_object::PaintObject::Fixture(&node), &context);
            crate::svg_model_object_painter::SVGModelObjectPainter::PaintOutline(crate::paint_object::PaintObject::Fixture(&node), &context);
            context.borrow_mut().EndGeometry(crate::paint_object::PaintObject::Fixture(&node));
            context.borrow_mut().Finish();
        }

        assert!(output
            .display_items.get(&crate::artifact_access::artifact_access())
            .iter()
            .any(|item| item.id.r#type == DisplayItemIdType::kSVGMask));
        assert!(output.items.iter().any(|item| {
            item.node_id == fragment.ViewNodeId() && item.r#type == DisplayItemType::kDrawMask
        }));
        let mask = output
            .items
            .iter()
            .position(|item| item.r#type == DisplayItemType::kDrawMask)
            .unwrap();
        let outline = output
            .items
            .iter()
            .enumerate()
            .skip(mask + 1)
            .find(|(_, item)| {
                item.node_id == fragment.ViewNodeId()
                    && item.phase == PaintPhase::kSelfOutlineOnly
                    && (item.r#type as u8) >= (DisplayItemType::kDrawRect as u8)
            })
            .map(|(index, _)| index)
            .expect("SVG outline follows the mask source");
        assert!(mask < outline);
    }

    #[test]
    #[ignore = "TODO(LC2): needs a fixture with a live ComputedStyle (DOM builder)"]
    fn shape_disabled_rendering_precedes_reference_filter_behavior() {
        use paint_input_types::layout_input::SvgShapeData;
        use paint_input_types::paint_input::PaintFilterOperation;
        use paint_artifact::paint_flags::PaintFlag;

        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.source_kind = NodeKind::kSvgShape;
        fragment.paint.svg_shape = Some(std::sync::Arc::new(SvgShapeData::default()));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut output = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = crate::paint_info::PaintInfo::new(&context, PaintPhase::kForeground);
        assert!(!ScopedSVGPaintState::ShouldPaint(crate::paint_object::PaintObject::Fixture(&node), &paint_info));

        let shape = std::sync::Arc::make_mut(
            node.fragment
                .as_mut()
                .unwrap()
                .paint
                .svg_shape
                .as_mut()
                .unwrap(),
        );
        shape.geometry = SvgShapeGeometry::kRectangle;
        shape.bounds_width = 10.0;
        shape.bounds_height = 10.0;
        assert!(ScopedSVGPaintState::ShouldPaint(crate::paint_object::PaintObject::Fixture(&node), &paint_info));
        assert!(!ScopedSVGPaintState::PaintsContent(crate::paint_object::PaintObject::Fixture(&node)));
        assert!(ScopedSVGPaintState::NeedsReferenceFilterChunk(
            crate::paint_object::PaintObject::Fixture(&node),
            &paint_info
        ));

        let clip_info = crate::paint_info::PaintInfo::new_with_flags(
            &context,
            PaintPhase::kForeground,
            false,
            PaintFlag::kPaintingClipPathAsMask,
        );
        assert!(!ScopedSVGPaintState::ShouldPaint(crate::paint_object::PaintObject::Fixture(&node), &clip_info));
        assert!(!ScopedSVGPaintState::NeedsReferenceFilterChunk(
            crate::paint_object::PaintObject::Fixture(&node), &clip_info
        ));

        assert!(!ScopedSVGPaintState::ShouldPaint(crate::paint_object::PaintObject::Fixture(&node), &paint_info));
    }
}
