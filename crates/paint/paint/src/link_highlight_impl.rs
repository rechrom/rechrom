//! core/paint/link_highlight_impl.cc. The highlight is painted after the
//! frame tree, with the target fragment's transform and clip. A separate
//! opacity effect gives the recording its own composited picture layer.
use crate::paint_engine::{DisplayItem, DisplayItemType, PaintContext, PaintPhase, PaintRect};
use layout::result::LayoutPaintOutput;
use paint_artifact::display_item_id::{DisplayItemId, DisplayItemIdType};
use paint_artifact::paint_property_tree::{EffectPaintPropertyNode, PropertyTreeState};
use paint_artifact::{DisplayItemClientInfo, DrawingRecorder};
use paint_input_types::paint_input::{PaintCornerRadii, PaintCornerRadius};
use paint_painter_base::paint_object::{PaintObject, PaintWalkContext};
use std::{cell::RefCell, sync::Arc};

pub(crate) struct LinkHighlightImpl {
    node_id: u64,
    client_id: u64,
    effect: Option<Arc<EffectPaintPropertyNode>>,
}

impl LinkHighlightImpl {
    pub fn new(target: crate::mutation::TapHighlight) -> Self {
        Self {
            node_id: target.node_id,
            client_id: target.client_id,
            effect: None,
        }
    }

    fn Effect(&mut self, context: &RefCell<PaintContext<'_>>) -> Arc<EffectPaintPropertyNode> {
        self.effect
            .get_or_insert_with(|| {
                let root = PropertyTreeState::Root();
                let mut state =
                    paint_artifact::property_cell::with_access(|a| root.effect.state(a).clone());
                state.parent = Some(root.effect);
                state.direct_compositing_reasons = foundation::CompositingReasons::FromReason(
                    foundation::CompositingReason::kActiveOpacityAnimation,
                );
                state.compositor.compositor_element_id =
                    foundation::CompositorElementIdFromUniqueObjectId(
                        self.client_id,
                        foundation::CompositorElementIdNamespace::kPrimaryEffect,
                    );
                Arc::new(
                    EffectPaintPropertyNode::new(
                        Default::default(),
                        context.borrow_mut().AllocatePropertyId(),
                        state,
                    )
                    .with_filter_presence()
                    .with_inherited_view_transition(),
                )
            })
            .clone()
    }

    pub fn Paint(&mut self, layout: &LayoutPaintOutput<'_>, context: &RefCell<PaintContext<'_>>) {
        let mut index = 0;
        layout.VisitHighlightFragments(self.node_id, |cursor, style| {
            let node = PaintObject::FromCursor(cursor, PaintWalkContext::default());
            if !node
                .FragmentData()
                .is_some_and(|data| data.HasLocalBorderBoxProperties())
            {
                return;
            }
            let color = layout_style_paint::style_paint_values::StyleColor(
                style,
                style.TapHighlightColor(),
            );
            if color.alpha == 0.0 {
                return;
            }
            let offset = node.PaintOffset();
            let rects: Vec<_> = cursor
                .CollectHighlightRects()
                .into_iter()
                .map(|rect| {
                    node.PixelSnappedRect(&PaintRect {
                        x: offset.x + rect.offset.left.ToDouble(),
                        y: offset.y + rect.offset.top.ToDouble(),
                        width: rect.size.width.ToDouble(),
                        height: rect.size.height.ToDouble(),
                    })
                })
                .filter(|rect| rect.width > 0.0 && rect.height > 0.0)
                .collect();
            let Some(rect) = rects.first().copied() else {
                return;
            };
            let mut properties = node.properties().clone();
            properties.effect = self.Effect(context);
            let id = DisplayItemId {
                client_id: self.client_id,
                r#type: DisplayItemIdType::kFrameOverlay,
                fragment: index,
            };
            index += 1;
            let client = DisplayItemClientInfo {
                is_cacheable: false,
                invalidation_reason: None,
                is_just_created: false,
            };
            let previous = context
                .borrow_mut()
                .replace_chunk_id_and_properties_raw(id, client, properties);
            let drawing = DrawingRecorder::with_client(context, node, id, client, rect);
            let mut item = DisplayItem {
                node_id: self.node_id,
                phase: PaintPhase::kForeground,
                rect,
                color,
                ..Default::default()
            };
            if rects.len() == 1 {
                let radius = 3.0_f64.min(rect.width * 0.5).min(rect.height * 0.5);
                let corner = PaintCornerRadius {
                    x: radius,
                    y: radius,
                };
                item.r#type = DisplayItemType::kDrawRoundedRect;
                item.corner_radii = PaintCornerRadii {
                    top_left: corner,
                    top_right: corner,
                    bottom_left: corner,
                    bottom_right: corner,
                };
            } else {
                // A single nonzero-fill path avoids painting overlap twice.
                item.r#type = DisplayItemType::kDrawPath;
                for part in rects {
                    drawing.UniteVisualRect(part);
                    item.path
                        .extend(paint_artifact::contoured_border_geometry::RoundedRectPath(
                            &part,
                            &PaintCornerRadii::default(),
                        ));
                }
            }
            context.borrow_mut().Append(item, node);
            drop(drawing);
            context.borrow_mut().restore_chunk_properties(previous);
        });
    }
}
