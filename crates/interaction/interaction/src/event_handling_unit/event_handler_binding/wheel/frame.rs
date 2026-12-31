//! The document and view for one local frame's wheel packet. DOM
//! dispatch contributes directly to the enclosing input result.
use super::{
    EventTargetRef, InteractionDocument, InteractionError, WebInputEventResult, WebMouseWheelEvent,
};
use crate::event_dispatcher::{
    DomEventTargets, EventDispatcher, EventRef, HostTargetId, MouseFrameGeometryRef,
    NativeDispatchEventResult, PointF,
};
use interaction_event_dispatch::core::events::wheel_event::WheelEventWindow;
use interaction_event_handling::{IWheelInputEngine, WheelInput};
use interaction_scrolling::core::input::{
    event_handler::EventHandlerScrollRouting,
    mouse_wheel_event_manager::{WheelHitTestResult, WheelTargetQuery},
};
use std::cell::Cell;

pub(super) fn Handle(
    engine: &dyn IWheelInputEngine,
    dispatcher: &EventDispatcher<'_, '_>,
    routing: &EventHandlerScrollRouting,
    event: &WebMouseWheelEvent,
    subframes: &dyn Fn(&EventTargetRef, &WebMouseWheelEvent) -> Option<WebInputEventResult>,
) -> Result<WebInputEventResult, InteractionError> {
    let query = PageWheelTargetQuery {
        document: PageWheelDocumentQuery {
            dispatcher,
            error: Cell::new(None),
        },
        view: PageWheelFrameView {
            frame: dispatcher
                .units
                .event_handling
                .mouse_frame_geometry
                .borrow()
                .clone(),
        },
        subframes,
    };
    let result = engine.HandleInput(&WheelInput::new(
        routing.GetMouseWheelEventManager(),
        event,
        &query,
    ));
    if let Some(error) = query.document.error.get() {
        return Err(InteractionError::SourceInput(format!("{error:?}")));
    }
    Ok(result)
}

/// The frame's Document and LayoutView as MouseWheelEventManager reads them
/// for one wheel event. The manager retains only its canonical EventTarget
/// between phases; hit-test geometry never escapes this synchronous
/// transaction.
struct PageWheelDocumentQuery<'scope, 'listener, 'frame> {
    dispatcher: &'scope EventDispatcher<'listener, 'frame>,
    error: Cell<Option<crate::hit_testing_unit::pointer_hit_test::PointerGeometryError>>,
}

impl PageWheelDocumentQuery<'_, '_, '_> {
    fn FrameGeometry(&self) -> Option<MouseFrameGeometryRef> {
        self.dispatcher
            .units
            .event_handling
            .mouse_frame_geometry
            .borrow()
            .clone()
    }
}

// The Document half of the wheel transaction (mouse_wheel_event_manager.cc:
// 44,98,102-103,140-143).
impl PageWheelDocumentQuery<'_, '_, '_> {
    fn HasLayoutView(&self) -> bool {
        self.FrameGeometry()
            .is_some_and(|geometry| geometry.HasFrameView())
    }

    fn Window(&self) -> WheelEventWindow {
        WheelEventWindow {
            view: self.dispatcher.targets.WindowView(),
            device_pixel_ratio: self
                .FrameGeometry()
                .and_then(|geometry| geometry.DevicePixelRatio())
                .unwrap_or(1.0),
            coordinates: self.dispatcher.MouseCoordinateContext(),
            intervention: None,
        }
    }

    fn IsVerticalScrollEnforced(&self) -> bool {
        // Rechrom has no Document vertical-scroll enforcement owner. This is
        // the source field's default value, not an adapter policy branch.
        false
    }

    /// doc->GetLayoutView()->HitTest(location, result)
    /// (mouse_wheel_event_manager.cc:139-143): LayoutView::HitTest of this
    /// frame's own Document (its PrePaintClean lifecycle, then the
    /// translated PaintLayer hit test, layout_view.cc:131-231), at the point
    /// FindTargetNode converted into this frame (LocalFrameView::
    /// ConvertFromRootFrame). The same entry serves the local root and a
    /// child frame the wheel was routed to; the request has no
    /// kAllowChildFrameContent, so the hit stays in this frame's Document.
    fn HitTest(
        &self,
        location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
        request: &interaction_hit_testing::core::layout::hit_test_request::HitTestRequest<
            '_,
            (),
            (),
        >,
    ) -> WheelHitTestResult {
        use crate::hit_testing_unit::pointer_hit_test::PointerGeometryError;
        let none = WheelHitTestResult {
            inner_node: None,
            over_scrollbar: false,
        };
        let Some(geometry) = self.dispatcher.units.PointerGeometry() else {
            return none;
        };
        let hit = match geometry.HitTestInLocalFrame(location.clone(), request.GetType()) {
            Ok(hit) => hit,
            // A frame without its LayoutView or first layout hits nothing.
            Err(PointerGeometryError::NoLayout | PointerGeometryError::Detached) => return none,
            Err(error) => {
                self.error.set(Some(error));
                return none;
            }
        };
        // HitTestResult::InnerNode, a Node of this Document (the scrollbar
        // step of LayoutView::HitTestNoLifecycleUpdate already named the
        // scrollbar's owner).
        let inner_node = hit.result.InnerNode().and_then(|node| {
            let same_document = {
                let owner = self.dispatcher.document.borrow();
                node.ArenaId() == owner.GetDocument().ArenaId()
            };
            if same_document {
                self.dispatcher.targets.LiveTarget(*node)
            } else {
                None
            }
        });
        WheelHitTestResult {
            inner_node,
            over_scrollbar: hit.result.GetScrollbar().is_some(),
        }
    }
}

struct PageWheelFrameView {
    frame: Option<MouseFrameGeometryRef>,
}

// LocalFrameView::ConvertFromRootFrame (mouse_wheel_event_manager.cc:137-138).
impl PageWheelFrameView {
    fn ConvertFromRootFrame(&self, point: gfx::Point) -> foundation::PhysicalOffset {
        let point = PointF::new(point.x() as f32, point.y() as f32);
        let converted = self
            .frame
            .as_ref()
            .and_then(|frame| frame.ConvertFromRootFrame(point))
            .unwrap_or(point);
        foundation::PhysicalOffset::new(
            foundation::LayoutUnit::from_f64(f64::from(converted.x())),
            foundation::LayoutUnit::from_f64(f64::from(converted.y())),
        )
    }
}

struct PageWheelTargetQuery<'scope, 'listener, 'frame> {
    document: PageWheelDocumentQuery<'scope, 'listener, 'frame>,
    view: PageWheelFrameView,
    subframes: &'scope dyn Fn(&EventTargetRef, &WebMouseWheelEvent) -> Option<WebInputEventResult>,
}

impl WheelTargetQuery for PageWheelTargetQuery<'_, '_, '_> {
    fn HasLayoutView(&self) -> bool {
        self.document.HasLayoutView()
    }

    fn HitTest(
        &self,
        location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
        request: &interaction_hit_testing::core::layout::hit_test_request::HitTestRequest<
            '_,
            (),
            (),
        >,
    ) -> WheelHitTestResult {
        self.document.HitTest(location, request)
    }

    fn ConvertFromRootFrame(&self, point: gfx::Point) -> foundation::PhysicalOffset {
        self.view.ConvertFromRootFrame(point)
    }

    fn DOM(&self) -> &InteractionDocument {
        &self.document.dispatcher.document
    }

    fn Targets(&self) -> &DomEventTargets {
        &self.document.dispatcher.targets
    }

    fn HasLayoutObject(&self, node: &EventTargetRef) -> bool {
        // The frame geometry still names LayoutObjects by node id.
        let Some(node_id) = HostTargetId(node) else {
            return false;
        };
        self.view
            .frame
            .as_ref()
            .is_some_and(|geometry| geometry.HasLayoutObject(node_id))
    }

    fn TargetWindow(&self, _target: &EventTargetRef) -> WheelEventWindow {
        self.document.Window()
    }

    fn IsVerticalScrollEnforced(&self, _target: &EventTargetRef) -> bool {
        self.document.IsVerticalScrollEnforced()
    }

    fn DispatchEvent(
        &self,
        target: &EventTargetRef,
        event: &EventRef,
    ) -> NativeDispatchEventResult {
        if HostTargetId(target).is_none() {
            return NativeDispatchEventResult::kNotCanceled;
        }
        event.borrow_mut().BaseEventMut().SetTrusted(true);
        self.document
            .dispatcher
            .DispatchCanonicalEventTarget(target, event.clone())
            .0
    }

    fn HandleSubframeWheelEvent(
        &self,
        target: &EventTargetRef,
        event: &WebMouseWheelEvent,
    ) -> Option<WebInputEventResult> {
        (self.subframes)(target, event)
    }
}
