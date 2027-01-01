//! MouseEvent::ComputeRelativePosition and live Scrollbar / resizer input.
//! core/events/mouse_event.cc:457-526, core/scroll/scrollbar.cc:386-429,
//! core/input/pointer_event_manager.cc:901-954 and
//! core/paint/paint_layer_scrollable_area.cc:900-933,2442-2515.
use foundation::{DynamicTo, Persistent, PhysicalOffset};
use layout_base::engine::pointer::mouse_coordinates::{
    NativeDragNodeImageGeometry, NativeMouseCoordinateLayout, NativeRegisteredScrollableArea,
};
use layout_base::engine::pointer::pointer_scroll_controls::{
    NativeMacScrollbarAnimationUpdate, NativeOverlayVisibilityUpdate, NativePointerResizeArea,
    NativeResizePlan, NativeScrollbarInteraction, PointerMutation,
};
use layout_base::internal::{
    layout_box::LayoutBox,
    layout_scrollable_area::{PaintLayerScrollableArea, ResizerHitTestType},
    layout_view::LayoutView,
    map_coordinates_flags::{MapCoordinatesFlags, MapCoordinatesMode},
    scrollbar::Scrollbar,
    scrollbar_orientation::ScrollbarOrientation,
};
use layout_base::layout_engine::{ILayoutPointerEngine, LayoutRead};

pub struct LayoutPointerEngine;

impl LayoutPointerEngine {
    fn Viewport<'a>(&self, pass: LayoutRead<'a>) -> Option<&'a PaintLayerScrollableArea> {
        let root = pass.Tree()?.Root();
        let box_ = unsafe { DynamicTo::<LayoutBox>(root).as_ref() }?;
        unsafe { box_.GetScrollableArea().as_ref() }
    }
}

impl ILayoutPointerEngine for LayoutPointerEngine {
    fn Apply(&self, pass: LayoutRead<'_>, mutation: PointerMutation<'_>) -> bool {
        match mutation {
            PointerMutation::ScrollbarFadeTimerFired(area) => {
                area.FadeOverlayScrollbarsTimerFired(pass)
            }
            PointerMutation::SetResizeAreaInResizeMode { area, value } => {
                area.SetInResizeMode(pass, value)
            }
        }
        true
    }

    fn MouseCoordinateLayout(
        &self,
        pass: LayoutRead<'_>,
        id: u64,
    ) -> Option<NativeMouseCoordinateLayout> {
        pass.Tree()?.MouseTarget(id)
    }

    fn MouseLocalPoint(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
        point: gfx::PointF,
    ) -> gfx::PointF {
        target.WithObject(pass, |object| {
            object.AbsoluteToLocalPointF(&point, MapCoordinatesFlags::empty())
        })
    }

    fn MouseLayerOrigin(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
    ) -> (f32, f32) {
        target.WithObject(pass, |object| {
            let layer = unsafe { object.EnclosingLayer().as_ref() }
                .expect("source laid-out object has enclosing layer");
            let layer = unsafe { layer.EnclosingSelfPaintingLayer().as_ref() }
                .expect("source root self-painting layer");
            let p = layer.GetLayoutObject().LocalToAbsolutePointPhysical(
                &PhysicalOffset::default(),
                MapCoordinatesFlags::empty(),
            );
            (p.left.ToFloat(), p.top.ToFloat())
        })
    }

    fn MouseLayoutViewportScrollOffset(&self, pass: LayoutRead<'_>) -> Option<(f32, f32)> {
        let offset = self.Viewport(pass)?.GetScrollOffset();
        Some((offset.x(), offset.y()))
    }

    fn MouseLayoutViewportScrollOffsetInt(&self, pass: LayoutRead<'_>) -> Option<(i32, i32)> {
        let offset = self.Viewport(pass)?.ScrollOffsetInt();
        Some((offset.x(), offset.y()))
    }

    fn RegisteredScrollableAreas(
        &self,
        pass: LayoutRead<'_>,
    ) -> Vec<NativeRegisteredScrollableArea> {
        let Some(tree) = pass.Tree() else {
            return Vec::new();
        };
        pass.WithLayoutTables(|| {
            let view = unsafe { DynamicTo::<LayoutView>(tree.Root()).as_ref() }
                .expect("source LayoutView root");
            view.RegisteredScrollableAreas()
                .into_iter()
                .map(NativeRegisteredScrollableArea::new)
                .collect()
        })
    }

    /// SimulatedEventUtil::PopulateMouseEventInitCoordinates, cc:55-60.
    fn SimulatedClickRootFrameCenter(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
    ) -> Option<(PhysicalOffset, f32)> {
        target.WithObject(pass, |object| {
            let box_ = unsafe { DynamicTo::<LayoutBox>(object).as_ref() }?;
            let center = box_.PhysicalBorderBoxRect().Center();
            let root_center = object.LocalToAncestorPointPhysical(
                &center,
                std::ptr::null(),
                MapCoordinatesFlags::from_mode(MapCoordinatesMode::kTraverseDocumentBoundaries),
            );
            Some((root_center, object.StyleRef().EffectiveZoom()))
        })
    }

    fn AbsoluteBoundingBoxIncludingDescendants(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
    ) -> gfx::Rect {
        target.WithObject(pass, |object| {
            object.AbsoluteBoundingBoxRectIncludingDescendants()
        })
    }

    /// data_transfer.cc:109-134. PrePaint owns the committed paint offset.
    fn DragNodeImageGeometry(
        &self,
        pass: LayoutRead<'_>,
        target: &NativeMouseCoordinateLayout,
    ) -> Option<NativeDragNodeImageGeometry> {
        if target.IsDetached() {
            return None;
        }
        target.WithObject(pass, |object| {
            let mut layer = unsafe { object.EnclosingLayer().as_ref() }
                .expect("source laid-out node has its enclosing PaintLayer");
            if !layer.GetLayoutObject().IsStackingContext() {
                layer = unsafe { layer.AncestorStackingContext().as_ref() }
                    .expect("source enclosing layer has a root stacking context");
            }
            let bounds = object.AbsoluteBoundingBoxRectIncludingDescendants();
            let bounds = gfx::Rect::new(
                gfx::Point::new(bounds.x(), bounds.y()),
                gfx::Size::new(bounds.width().min(8192), bounds.height().min(8192)),
            );
            let bounds = gfx::RectF::new(
                gfx::PointF::new(bounds.x() as f32, bounds.y() as f32),
                gfx::SizeF::new(bounds.width() as f32, bounds.height() as f32),
            );
            let bounds = layer
                .GetLayoutObject()
                .AbsoluteToLocalQuad(&gfx::QuadF::from(bounds), MapCoordinatesFlags::empty())
                .BoundingBox();
            Some(NativeDragNodeImageGeometry {
                layer_client_id: layer.Id(),
                bounding_box: bounds,
            })
        })
    }

    fn PointerScrollbarInteraction(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        interaction: NativeScrollbarInteraction,
        is_popup: bool,
    ) -> Option<(NativePointerResizeArea, NativeOverlayVisibilityUpdate)> {
        pass.WithLayoutTables(|| {
            let area = unsafe { scrollbar.ScrollableArea().as_mut()? };
            if area.HasBeenDisposed() {
                return None;
            }
            if matches!(
                interaction,
                NativeScrollbarInteraction::Entered | NativeScrollbarInteraction::Exited
            ) {
                area.NotifyMacScrollbarMouseInteraction(
                    scrollbar as *const _ as *mut _,
                    matches!(interaction, NativeScrollbarInteraction::Entered),
                );
            }
            let update = area.HandleScrollbarInteraction(interaction, is_popup);
            Some((
                NativePointerResizeArea::new(Persistent::from_ptr(area)),
                update,
            ))
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn PublishPointerMacScrollbarAnimation(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        thumb: f32,
        track: f32,
        width: i32,
        thumb_dirty: bool,
        track_dirty: bool,
        hidden: Option<bool>,
    ) -> Option<NativeMacScrollbarAnimationUpdate> {
        pass.WithLayoutTables(|| {
            let Some(area) = (unsafe { scrollbar.ScrollableArea().as_mut() }) else {
                return None;
            };
            let orientation = scrollbar.Orientation();
            let hidden_before = area.ScrollbarsHiddenIfOverlay();
            if !area.PublishMacScrollbarAnimation(
                orientation == ScrollbarOrientation::kHorizontalScrollbar,
                thumb,
                track,
                width,
                thumb_dirty,
                track_dirty,
                hidden,
            ) {
                return None;
            }
            let box_ = unsafe { &*area.GetLayoutBox() };
            Some(NativeMacScrollbarAnimationUpdate {
                compositor_element_id: area.GetScrollbarElementId(orientation),
                target_node_id: box_.NearestDOMNodeId()?,
                painted_opacity: area.ScrollbarPaintedOpacity(orientation),
                painted_thumb_width: area.ScrollbarPaintedThumbWidth(scrollbar),
                needs_repaint: thumb_dirty || track_dirty,
                hidden_changed: hidden_before != area.ScrollbarsHiddenIfOverlay(),
            })
        })
    }

    /// scrollbar.cc:226-231,845-855. Geometry is evaluated at the source
    /// ScrollAnimator's DesiredTargetOffset, preserving its native theme.
    fn PointerScrollbarTargetThumbGeometry(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        target: gfx::Vector2dF,
    ) -> (i32, i32) {
        pass.WithLayoutTables(|| {
            let state = scrollbar
                .InputScrollState()
                .expect("connected source scrollbar");
            let position = if state.horizontal {
                target.x() - state.minimum_offset.x()
            } else {
                target.y() - state.minimum_offset.y()
            };
            let geometry = scrollbar.ThemeGeometryAt(position);
            (
                geometry.track_position + geometry.thumb_position,
                geometry.thumb_length,
            )
        })
    }

    fn PointerResizeAreaForNode(
        &self,
        pass: LayoutRead<'_>,
        node: u64,
    ) -> Option<NativePointerResizeArea> {
        pass.WithLayoutTables(|| {
            let object = pass.Tree()?.GetLayoutObjectForNode(node)?;
            let layer = unsafe { object.EnclosingLayer().as_ref() }?;
            let area = unsafe { layer.GetLayoutObject().GetScrollableArea().as_ref() }?;
            (!area.HasBeenDisposed()).then(|| {
                NativePointerResizeArea::new(Persistent::from_ptr(
                    std::ptr::from_ref(area).cast_mut(),
                ))
            })
        })
    }

    fn PointerResizeAreaInResizeMode(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
    ) -> bool {
        area.WithArea(pass, |area| !area.HasBeenDisposed() && area.InResizeMode())
    }

    fn PointerResizeAreaHasLayerAndLayoutBox(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
    ) -> bool {
        area.WithArea(pass, |area| {
            !area.HasBeenDisposed()
                && unsafe { area.GetLayoutBox().as_ref() }
                    .is_some_and(|box_| !box_.Layer().is_null())
        })
    }

    /// PaintLayerScrollableArea::IsAbsolutePointInResizeControl
    /// (paint_layer_scrollable_area.cc:2311-2322): a mouse press tests the
    /// pointer resizer (event_handler.cc:992-1000), a touch pointer the
    /// expanded touch resizer (pointer_event_manager.cc:901-954).
    fn PointerResizeAreaContainsPoint(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point: gfx::Point,
        hit_test_type: ResizerHitTestType,
    ) -> bool {
        area.WithArea(pass, |area| {
            !area.HasBeenDisposed() && area.IsAbsolutePointInResizeControl(&point, hit_test_type)
        })
    }

    fn InitializePointerResizeTransform(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point: gfx::Point,
    ) -> gfx::Transform {
        area.WithArea(pass, |area| area.InitializeResizeTransform(&point))
    }

    fn PlanPointerResize(
        &self,
        pass: LayoutRead<'_>,
        area: &NativePointerResizeArea,
        point_in_containing_frame: gfx::Point,
        transform: &gfx::Transform,
    ) -> Option<NativeResizePlan> {
        area.WithArea(pass, |area| {
            if area.HasBeenDisposed() {
                return None;
            }
            area.PlanResizeInContainingFrame(point_in_containing_frame, transform)
        })
    }

    /// Scrollbar::ConvertFromRootFrame after the FrameView conversion,
    /// scrollbar.cc:808-830 and paint_layer_scrollable_area.cc:388-398.
    fn PointerScrollbarPointFromRootFrame(
        &self,
        pass: LayoutRead<'_>,
        scrollbar: &Scrollbar,
        point: gfx::Point,
    ) -> gfx::Point {
        if pass.Tree().is_none() {
            return point;
        }
        pass.WithLayoutTables(|| scrollbar.ConvertContainingFramePointToScrollbar(point))
    }
}
