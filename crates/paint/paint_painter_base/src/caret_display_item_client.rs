//! Blink paints block carets before editor text and bar/underscore carets
//! after it, under the normal clip/transform/effect state
//! (BoxFragmentPainter::PaintCaretsIfNeeded).
use crate::paint_object::FragmentPaintOffset;
use crate::paint_context::ObjectPaintChunkProperties as _;
use paint_artifact::geometry_mapper::SourceToDestinationRect;
use paint_artifact::paint_property_tree::PropertyTreeState;
use paint_artifact::ScopedPaintChunkProperties;
use crate::display_item_id::{DisplayItemId, DisplayItemIdType};
use crate::drawing_recorder::DrawingRecorder;
use crate::paint_chunker::DisplayItemClientInfo;
use crate::{
    paint_context::PaintContext,
    paint_engine::{CaretGeometry, DisplayItem, DisplayItemType, PaintPhase},
    paint_object::PaintObject,
    PaintRect,
};
use layout::result::FragmentKind;
use std::cell::RefCell;

#[allow(non_snake_case)]
pub fn PaintCaret(node: PaintObject<'_, '_>, context: &RefCell<PaintContext<'_>>) {
    let Some(caret) = context.borrow().caret else {
        return;
    };
    let Some(local) = context.borrow().caret_local_rect else {
        return;
    };
    PaintCaretWithState(node, context, caret, local, false);
}

#[allow(non_snake_case)]
pub fn PaintDragCaret(node: PaintObject<'_, '_>, context: &RefCell<PaintContext<'_>>) {
    let Some(caret) = context.borrow().drag_caret else {
        return;
    };
    let Some(local) = context.borrow().drag_caret_local_rect else {
        return;
    };
    PaintCaretWithState(node, context, caret, local, true);
}

/// The caret rect, recorded at `node`'s paint offset, in root coordinates:
/// GeometryMapper::SourceToDestinationRect from the owner's
/// LocalBorderBoxProperties transform to the root transform.
#[allow(non_snake_case)]
fn CaretRectInRoot(node: PaintObject<'_, '_>, rect: PaintRect) -> Option<PaintRect> {
    let local = &node.properties().transform;
    PropertyTreeState::WithRoot(|root| SourceToDestinationRect(local, &root.transform, rect))
}

#[allow(non_snake_case)]
fn PaintCaretWithState(
    node: PaintObject<'_, '_>,
    context: &RefCell<PaintContext<'_>>,
    caret: crate::paint_engine::CaretPosition,
    local: layout::values::LocalCaretRect,
    drag: bool,
) {
    if caret.selection.is_some() && caret.composition.is_none() {
        return;
    }
    let fragment = node.Fragment().expect("caret owner");
    let matches_painter = caret
        .native
        .map_or(fragment.ViewNodeId() == caret.node_id, |native| {
            node.SourceCursor()
                .is_some_and(|cursor| native.Matches(cursor))
        });
    if !matches_painter
        || fragment.ViewKind() != FragmentKind::kBox
        || (caret.native.is_none() && !fragment.ViewEstablishesPaintState())
    {
        return;
    }
    // The caret owner's live style (CaretDisplayItemClient::UpdateStyle-
    // AndLayoutIfNeeded reads `layout_block->StyleRef()`'s
    // ResolvedCaretColor(), caret_display_item_client.cc).
    let style = fragment.Style();
    let mut color = caret.native.map_or_else(
        || {
            style.map_or_else(Default::default, |style| {
                layout_style_paint::style_paint_values::ColorValue(style.ResolvedCaretColor())
            })
        },
        |native| native.color,
    );
    if caret.native.is_none()
        && context.borrow().caret_shape
            == Some(paint_input_types::CaretShape::kBlock)
        && style.is_some_and(|style| style.IsCaretColorAuto() && style.IsCaretTextColorAuto())
    {
        color.alpha = 0.5;
    }
    // The caret paints at the FragmentData PaintOffset (FragmentPaintOffset):
    // LOCAL to the owner's LocalBorderBoxProperties transform, which
    // GeometryMapper maps to the root (CaretDisplayItemClient's
    // LocalToAncestor mapping of the caret rect).
    let paint_offset = FragmentPaintOffset(node);
    let rect = PaintRect {
        x: (paint_offset.x + local.offset.x).round(),
        y: (paint_offset.y + local.offset.y).round(),
        width: local.size.width,
        height: local.size.height.round().max(1.0),
    };
    let border = fragment.Borders();
    let padding = fragment.Padding();
    let content = PaintRect {
        x: paint_offset.x + border.left + padding.left,
        y: paint_offset.y + border.top + padding.top,
        width: (fragment.ViewSize().width - border.left - border.right - padding.left - padding.right)
            .max(0.0),
        height: (fragment.ViewSize().height - border.top - border.bottom - padding.top - padding.bottom)
            .max(0.0),
    };
    if let Some(root_rect) = (!drag)
        .then(|| CaretRectInRoot(node, rect))
        .flatten()
    {
        context.borrow_mut().SetCaretGeometry(CaretGeometry {
            node_id: caret.node_id,
            rect: root_rect,
            visible: caret.visible && caret.selection.is_none(),
        });
    }
    // A selected preedit still publishes its focus rectangle to the platform
    // candidate window, while the selected text has no visible insertion bar.
    if caret.selection.is_some() {
        return;
    }
    let _caret_properties = if drag {
        ScopedPaintChunkProperties::drag_caret(context, caret, node)
    } else {
        ScopedPaintChunkProperties::caret(context, caret, node)
    };
    // The flat replay backend has no property-tree compositor. Apply the same
    // effect opacity outside the drawing record; blinking does not remove the
    // caret DrawingDisplayItem (FrameCaret::CaretEffectNodeState .cc:90-94).
    if !drag {
        context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kSaveLayerAlpha,
                phase: PaintPhase::kForeground,
                node_id: caret.node_id,
                rect,
                opacity: if caret.visible { 1.0 } else { 0.001 },
                ..Default::default()
            },
            node,
        );
    }
    // FrameCaret::PaintCaret uses the independent CaretDisplayItemClient and
    // kCaret (frame_caret.cc:298), inheriting the active fragment scope via
    // PaintController::CreateAndAppend (paint_controller.h:219). If an outer recorder
    // is active (text-combine), caret operations belong to that existing record
    // (caret_display_item_client.cc:386-394).
    let in_drawing = context.borrow().InDrawingRecorder();
    let drawing = (!in_drawing).then(|| {
        DrawingRecorder::with_client(
            context,
            node,
            DisplayItemId {
                client_id: caret.display_item_client_id,
                r#type: if drag {
                    DisplayItemIdType::kDragCaret
                } else {
                    DisplayItemIdType::kCaret
                },
                fragment: node.DisplayItemFragment(),
            },
            DisplayItemClientInfo {
                is_cacheable: caret.display_item_client_is_cacheable,
                invalidation_reason: Some(caret.display_item_client_invalidation_reason),
                is_just_created: caret.display_item_client_is_just_created,
            },
            rect,
        )
    });
    let mut paint_context = context.borrow_mut();
    for item in [
        DisplayItem {
            r#type: DisplayItemType::kSave,
            ..Default::default()
        },
        DisplayItem {
            r#type: DisplayItemType::kClipRect,
            rect: content,
            ..Default::default()
        },
        DisplayItem {
            r#type: DisplayItemType::kDrawRect,
            rect,
            color,
            ..Default::default()
        },
        DisplayItem {
            r#type: DisplayItemType::kRestore,
            ..Default::default()
        },
    ]
    .into_iter()
    .filter(|item| {
        // Generic painters inherit their normal overflow clip; only controls
        // additionally clip the insertion caret to their inner editor.
        caret.native.is_none() || item.r#type != DisplayItemType::kClipRect
    }) {
        paint_context.Append(
            DisplayItem {
                node_id: caret.node_id,
                phase: PaintPhase::kForeground,
                ..item
            },
            node,
        );
    }
    drop(paint_context);
    drop(drawing);
    if !drag {
        // frame_caret.cc:298-305, caret_display_item_client.cc:401-422.
        // A blink changes the caret's opacity, not its selection geometry.
        use paint_artifact::{PaintSelectionBound, PaintSelectionBoundType};
        let mut paint = context.borrow_mut();
        let left = rect.x.round() as i32;
        let bound = PaintSelectionBound {
            bound_type: if paint.selection_handles_visible {
                PaintSelectionBoundType::Center
            } else {
                PaintSelectionBoundType::Hidden
            },
            edge_start: [left, rect.y.round() as i32],
            edge_end: [left, (rect.y + rect.height).round() as i32],
        };
        paint.RecordSelectionBounds(Some(bound), Some(bound));
        paint.Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase: PaintPhase::kForeground,
                node_id: caret.node_id,
                ..Default::default()
            },
            node,
        );
    }
}
