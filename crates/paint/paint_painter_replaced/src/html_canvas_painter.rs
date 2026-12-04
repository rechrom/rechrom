//! Unaccelerated HTMLCanvasPainter snapshot recording.
//!
//! Source: third_party/blink/renderer/core/paint/html_canvas_painter.cc:20-105.

#![allow(non_snake_case)]

// Painter family: replaced. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;
use paint_painter_base::FragmentDisplayItemClientInfo as _;

use crate::paint_object::FragmentPaintOffset;
use crate::box_painter_base::IsVisible;
use crate::display_item_id::DisplayItemIdType;
use crate::drawing_recorder::DrawingRecorder;
use crate::foreign_layer_display_item::RecordForeignLayer;
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType, RasterEffectOutset};
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use crate::PaintRect;
use foundation::InterpolationQuality;
use paint_artifact::DisplayItemClientInfo;
use paint_artifact::display_item_id::DisplayItemId;
use paint_painter_base::visited_dependent_color::{ColorLonghand, VisitedDependentColor};

pub struct HTMLCanvasPainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> HTMLCanvasPainter<'n, 'f, 'c, 'o> {
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self { node, context }
    }

    /// Records Chromium's ordinary, unaccelerated canvas snapshot path.
    /// Foreign-layer canvases stay a later compositor resource boundary.
    pub fn PaintReplaced(&self, paint_info: &PaintInfo<'_, '_>) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // html_canvas_painter.cc:34-41: the LayoutHTMLCanvas and its
        // ComputedStyle (`layout_html_canvas_.StyleRef()`).
        let layout_html_canvas = self
            .node
            .SourceCursor()
            .and_then(|cursor| cursor.GetLayoutReplaced())
            .expect("HTMLCanvasPainter paints a LayoutHTMLCanvas");
        debug_assert!(layout_html_canvas.IsCanvas());
        if layout_html_canvas.ChildPaintBlockedByDisplayLock() {
            return;
        }
        let style = self.node.Style();
        let content_rect = layout_html_canvas.ReplacedContentRect();
        let resource = self.node.DocumentResources().and_then(|resources| {
            resources
                .canvases
                .iter()
                .find(|resource| resource.dom_node_id == fragment.ViewNodeId())
        });
        // html_canvas_painter.cc:43-46.
        if paint_info.IsPrivacyPreserving()
            && resource.is_none_or(|resource| !resource.origin_clean)
        {
            return;
        }
        if resource.is_some_and(|resource| !resource.is_clear) {
            self.context.borrow_mut().SetFirstContentfulPaint();
        }
        // html_canvas_painter.cc:40-41 keeps the unaccelerated paint rect in
        // physical coordinates. Only the foreign-layer branch pixel-snaps.
        let destination = PaintRect {
            x: FragmentPaintOffset(self.node).x + content_rect.offset.left.ToDouble(),
            y: FragmentPaintOffset(self.node).y + content_rect.offset.top.ToDouble(),
            width: content_rect.size.width.ToDouble(),
            height: content_rect.size.height.ToDouble(),
        };
        if destination.width <= 0.0
            || destination.height <= 0.0
            || !IsVisible(self.node, &destination)
        {
            return;
        }
        // html_canvas_painter.cc:53-67. Canvas subtree display lists keep a
        // DOM-node placeholder rather than embedding a potentially accelerated
        // child snapshot. PaintArtifactCompositor resolves it recursively when
        // the parent canvas requests its child PaintRecord.
        if layout_html_canvas.IsInCanvasSubtree() {
            let item_type = DisplayItemIdType::PaintPhaseToDrawingType(paint_info.phase);
            if DrawingRecorder::UseCachedDrawingIfPossible(self.context, self.node, item_type) {
                return;
            }
            let _drawing = DrawingRecorder::new(
                self.context,
                self.node,
                item_type,
                self.node.EnclosingRect(destination),
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kCustomData,
                    phase: paint_info.phase,
                    node_id: fragment.ViewNodeId(),
                    custom_data_id: u32::try_from(fragment.ViewNodeId())
                        .expect("DOMNodeId must fit CustomDataOp's uint32 payload"),
                    ..Default::default()
                },
                self.node,
            );
            return;
        }
        // html_canvas_painter.cc:69-92. Printing/capture deliberately falls
        // through to the vector/software snapshot path. Nested canvases use
        // the separate CustomData substitution protocol and cannot publish a
        // foreign layer from inside that subtree.
        let layer = { self.context.borrow().ForeignLayerForNode(fragment.ViewNodeId()) };
        if let Some(layer) = layer {
            // html_canvas_painter.cc:74-79. Color::Rgb() quantizes the
            // resolved CSS color to SkColor before SkColor4f::FromColor.
            if layout_html_canvas.DrawsBackgroundOntoContentLayer() {
                // `layout_html_canvas.ResolveColor(GetCSSPropertyBackgroundColor())`.
                let mut color = layout_style_paint::paint_style_export::ColorValue(
                    VisitedDependentColor(style, ColorLonghand::kBackgroundColor, None),
                );
                let quantize = |component: f32| (component.clamp(0.0, 1.0) * 255.0).round() / 255.0;
                color.red = quantize(color.red);
                color.green = quantize(color.green);
                color.blue = quantize(color.blue);
                color.alpha = quantize(color.alpha);
                layer.SetBackgroundColor(color);
            }
            if !paint_info.ShouldOmitCompositingInfo() {
                let destination = self.node.PixelSnappedRect(&destination);
                layer.SetBounds(crate::ForeignLayerSize {
                    width: destination.width,
                    height: destination.height,
                });
                layer.SetIsDrawable(true);
                layer.SetHitTestable(true);
                let id = DisplayItemId {
                    client_id: fragment.paint.DisplayItemClientId(),
                    r#type: DisplayItemIdType::kForeignLayerCanvas,
                    fragment: self.node.DisplayItemFragment(),
                };
                RecordForeignLayer(
                    &mut self.context.borrow_mut(),
                    id,
                    DisplayItemClientInfo::from_fragment(fragment),
                    layer,
                    paint_input_types::layout_input::Offset {
                        x: destination.x,
                        y: destination.y,
                    },
                    RasterEffectOutset::kNone,
                    None,
                );
                return;
            }
        }
        let Some(resource) = resource else {
            return;
        };
        if resource.width == 0 || resource.height == 0 {
            return;
        }
        let item_type = DisplayItemIdType::PaintPhaseToDrawingType(paint_info.phase);
        if DrawingRecorder::UseCachedDrawingIfPossible(self.context, self.node, item_type) {
            return;
        }
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            item_type,
            self.node.EnclosingRect(destination),
        );
        // html_canvas_painter.cc:20-32. Canvas defaults to low interpolation;
        // pixelated/crisp-edges retain nearest-neighbour sampling.
        let image_interpolation_quality = match style.GetInterpolationQuality() {
            InterpolationQuality::kInterpolationNone => InterpolationQuality::kInterpolationNone,
            InterpolationQuality::kInterpolationLow
            | InterpolationQuality::kInterpolationMedium => InterpolationQuality::kInterpolationLow,
        };
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawImageRect,
                phase: paint_info.phase,
                node_id: fragment.ViewNodeId(),
                rect: destination,
                source_rect: PaintRect {
                    x: 0.0,
                    y: 0.0,
                    width: f64::from(resource.width),
                    height: f64::from(resource.height),
                },
                resource_id: resource.resource_id,
                image_interpolation_quality,
                dynamic_range_limit: *style.GetDynamicRangeLimit(),
                ..Default::default()
            },
            self.node,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pre_paint_tree_walk::PaintTreeNode;
    use crate::paint_context::PaintContext;
    use crate::{PaintPhase, PaintRecording};
    use canvas::CanvasPaintResource;
    use layout::result::{FragmentPaintData, ReplacedContentPaintData};
    use paint_input_types::PaintResources;
    use paint_input_types::layout_input::{Offset, Size};
    use paint_artifact::paint_flags::PaintFlag;
    use std::{
        any::Any,
        sync::{Arc, Mutex},
    };

    #[derive(Default)]
    struct CanvasLayerState {
        bounds: crate::ForeignLayerSize,
        drawable: bool,
        hit_testable: bool,
        background_color: Option<foundation::PaintColor>,
    }

    struct CanvasLayer {
        state: Mutex<CanvasLayerState>,
    }

    impl crate::ForeignLayer for CanvasLayer {
        fn LayerId(&self) -> i32 {
            55
        }

        fn Bounds(&self) -> crate::ForeignLayerSize {
            self.state.lock().unwrap().bounds
        }

        fn SetBounds(&self, bounds: crate::ForeignLayerSize) {
            self.state.lock().unwrap().bounds = bounds;
        }

        fn SetIsDrawable(&self, drawable: bool) {
            self.state.lock().unwrap().drawable = drawable;
        }

        fn SetHitTestable(&self, hit_testable: bool) {
            self.state.lock().unwrap().hit_testable = hit_testable;
        }

        fn SetBackgroundColor(&self, color: foundation::PaintColor) {
            self.state.lock().unwrap().background_color = Some(color);
        }

        fn EqualsLayer(&self, other: &dyn crate::ForeignLayer) -> bool {
            other
                .AsAny()
                .downcast_ref::<Self>()
                .is_some_and(|other| std::ptr::eq(self, other))
        }

        fn AsAny(&self) -> &dyn Any {
            self
        }
    }

    fn fragment(origin_clean: bool) -> FragmentPaintData {
        let mut fragment = FragmentPaintData::default();
        fragment.node_id = 42;
        fragment.paint.style.dynamic_range_limit =
            foundation::DynamicRangeLimit::from_mix(0.25, 0.5);
        fragment.paint.replaced_content = Some(ReplacedContentPaintData {
            offset: Offset { x: 3.25, y: 5.5 },
            size: Size {
                width: 20.5,
                height: 10.25,
            },
            is_canvas: true,
            ..Default::default()
        });
        fragment.resources = Some(Arc::new(PaintResources {
            canvases: vec![CanvasPaintResource {
                dom_node_id: 42,
                resource_id: 1 << 63,
                revision: 7,
                width: 2,
                height: 1,
                origin_clean,
                is_clear: false,
                pixels: Arc::new(vec![1, 2, 3, 4, 5, 6, 7, 8]),
            }].into(),
            ..Default::default()
        }));
        fragment
    }

    #[test]
    #[ignore = "TODO(LC2): the painter reads the live LayoutHTMLCanvas and ComputedStyle; this hand-built fixture has no source and needs the DOM builder"]
    fn records_unaccelerated_canvas_snapshot_with_canvas_sampling() {
        let fragment = fragment(true);
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 7.25, y: 11.125 };
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);

        HTMLCanvasPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);

        drop(paint_info);
        drop(context);
        assert!(recording.first_contentful_painted);
        assert_eq!(recording.items.len(), 1);
        let item = &recording.items[0];
        assert_eq!(item.r#type, DisplayItemType::kDrawImageRect);
        assert_eq!(item.resource_id, 1 << 63);
        assert_eq!(item.source_rect.width, 2.0);
        assert_eq!(item.source_rect.height, 1.0);
        assert_eq!(item.rect.x, 10.5);
        assert_eq!(item.rect.y, 16.625);
        assert_eq!(item.rect.width, 20.5);
        assert_eq!(item.rect.height, 10.25);
        assert_eq!(
            item.image_interpolation_quality,
            InterpolationQuality::kInterpolationLow
        );
        assert_eq!(
            item.dynamic_range_limit,
            foundation::DynamicRangeLimit::from_mix(0.25, 0.5)
        );
    }

    #[test]
    #[ignore = "TODO(LC2): the painter reads the live LayoutHTMLCanvas and ComputedStyle; this hand-built fixture has no source and needs the DOM builder"]
    fn privacy_preserving_paint_rejects_tainted_canvas_pixels() {
        let fragment = fragment(false);
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new_with_flags(
            &context,
            PaintPhase::kForeground,
            false,
            PaintFlag::kPrivacyPreserving,
        );

        HTMLCanvasPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);

        drop(paint_info);
        drop(context);
        assert!(recording.items.is_empty());
        assert!(!recording.first_contentful_painted);
    }

    #[test]
    #[ignore = "TODO(LC2): the painter reads the live LayoutHTMLCanvas and ComputedStyle; this hand-built fixture has no source and needs the DOM builder"]
    fn ignored_paint_timing_scope_suppresses_canvas_contentful_signal() {
        let fragment = fragment(true);
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        {
            let _scope = crate::ignore_paint_timing_scope::IgnorePaintTimingScope::new();
            crate::ignore_paint_timing_scope::IgnorePaintTimingScope::IncrementIgnoreDepth();
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);
            HTMLCanvasPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);
        }

        assert!(!recording.first_contentful_painted);
        assert_eq!(recording.items.len(), 1);
    }

    #[test]
    #[ignore = "TODO(LC2): the painter reads the live LayoutHTMLCanvas and ComputedStyle; this hand-built fixture has no source and needs the DOM builder"]
    fn clear_canvas_does_not_mark_first_contentful_paint() {
        let mut fragment = fragment(true);
        Arc::make_mut(&mut Arc::make_mut(fragment.resources.as_mut().unwrap()).canvases)[0].is_clear = true;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);
            HTMLCanvasPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);
        }

        assert!(!recording.first_contentful_painted);
        assert_eq!(recording.items.len(), 1);
    }

    #[test]
    #[ignore = "TODO(LC2): the painter reads the live LayoutHTMLCanvas and ComputedStyle; this hand-built fixture has no source and needs the DOM builder"]
    fn nested_canvas_records_custom_data_placeholder() {
        let mut fragment = fragment(true);
        fragment.paint.is_in_canvas_subtree = true;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);
            HTMLCanvasPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);
            context.borrow_mut().Finish();
        }

        assert!(recording.first_contentful_painted);
        assert_eq!(recording.items.len(), 1);
        assert_eq!(recording.items[0].r#type, DisplayItemType::kCustomData);
        assert_eq!(recording.items[0].custom_data_id, fragment.ViewNodeId() as u32);
        assert_eq!(recording.display_items.get(&crate::artifact_access::artifact_access()).len(), 1);
        assert_eq!(
            recording.display_items.get(&crate::artifact_access::artifact_access())[0].id.r#type,
            DisplayItemIdType::PaintPhaseToDrawingType(PaintPhase::kForeground)
        );
    }

    #[test]
    #[ignore = "TODO(LC2): the painter reads the live LayoutHTMLCanvas and ComputedStyle; this hand-built fixture has no source and needs the DOM builder"]
    fn ordinary_canvas_records_resident_foreign_layer() {
        let mut fragment = fragment(true);
        fragment
            .paint
            .replaced_content
            .as_mut()
            .unwrap()
            .draws_background_onto_content_layer = true;
        fragment.paint.style.background_color = foundation::PaintColor {
            red: 0.1,
            green: 0.5,
            blue: 1.2,
            alpha: 0.6,
        };
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 7.25, y: 11.125 };
        let layer = Arc::new(CanvasLayer {
            state: Mutex::new(CanvasLayerState::default()),
        });
        let mut layers = foundation::TrustedIdentityHashMap::default();
        layers.insert(
            fragment.ViewNodeId(),
            layer.clone() as Arc<dyn crate::ForeignLayer>,
        );
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        context.borrow_mut().BindForeignLayers(&layers);
        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);

        HTMLCanvasPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);
        context.borrow_mut().Finish();

        drop(paint_info);
        drop(context);
        assert!(recording.items.is_empty());
        assert_eq!(recording.display_items.get(&crate::artifact_access::artifact_access()).len(), 1);
        let access = crate::artifact_access::artifact_access();
        let item = &recording.display_items.get(&access)[0];
        assert_eq!(item.id.r#type, DisplayItemIdType::kForeignLayerCanvas);
        assert_eq!(item.GetForeignLayer().LayerId(), 55);
        assert_eq!(
            item.visual_rect,
            PaintRect {
                x: 11.0,
                y: 17.0,
                width: 20.0,
                height: 10.0,
            }
        );
        let state = layer.state.lock().unwrap();
        assert_eq!(state.bounds.width, 20.0);
        assert_eq!(state.bounds.height, 10.0);
        assert!(state.drawable);
        assert!(state.hit_testable);
        assert_eq!(
            state.background_color,
            Some(foundation::PaintColor {
                red: 26.0 / 255.0,
                green: 128.0 / 255.0,
                blue: 1.0,
                alpha: 153.0 / 255.0,
            })
        );
    }
}
