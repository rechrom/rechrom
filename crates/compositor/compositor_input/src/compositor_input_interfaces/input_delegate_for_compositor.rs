// Source: cc/input/compositor_input_interfaces.h:47-123 and cc/input/input_handler.h.
// The host lends D for one call. The handler owns no tree or facade. Keep the
// proxy entry points separate from the notifications used to drive a frame.
use super::CompositorDelegateForInput;
use crate::{
    actively_scrolling_type::ActivelyScrollingType,
    begin_frame::BeginFrameArgs,
    compositor_commit_data::CompositorCommitData,
    event_listener_properties::{EventListenerClass, EventListenerProperties},
    input_handler::{InputHandler, InputHandlerClient, InputHandlerView, TouchPanEnd},
    input_handler_types::{
        InputHandlerScrollEndResult, InputHandlerScrollResult, ScrollBeginThreadState,
        ScrollInputType, ScrollPhaseSource, ScrollStatus, ScrollVector, TouchStartOrMoveEventListenerType,
    },
    input_types::ElementId,
    metrics::MutatorHost,
    scroll_state::ScrollState,
    scrollbar_controller_boundary::{AutoscrollTask, IScrollbarRegistration},
    touch_action::TouchAction,
    TouchFlingStep,
};
use layerize_commit::geometry::{Point, Rect};
use scroll_animation::{TimeDelta, TimeTicks};
use std::sync::Arc;

// Declare each signature once. Only crossing the bound handler uses a vtable.
// InputHandler's own calls keep static dispatch over the same D.
macro_rules! input_interface {
    ($name:ident $(: $base:ident)? {
        $(fn $method:ident(&$($receiver:ident)+ $(, $arg:ident: $ty:ty)* $(,)?) $(-> $ret:ty)?;)*
    }) => {
        // Kept: cc::InputHandler implements cc::InputDelegateForCompositor
        // and the input entry points used by blink::InputHandlerProxy.
        pub trait $name<D: CompositorDelegateForInput> $(: $base<D>)? {
            $(fn $method(&$($receiver)+ $(, $arg: $ty)*) $(-> $ret)?;)*
        }
        impl<D: CompositorDelegateForInput> $name<D> for InputHandler {
            $(fn $method(&$($receiver)+ $(, $arg: $ty)*) $(-> $ret)? {
                InputHandler::$method(input_interface!(@this $($receiver)+) $(, $arg)*)
            })*
        }
    };
    (@this mut $this:ident) => { $this };
    (@this $this:ident) => { $this };
}

// Kept: cc::InputDelegateForCompositor (cc/input/compositor_input_interfaces.h:47-123).
input_interface! {
    IInputDelegateForCompositor {
        fn WillBeginImplFrame(&mut self, host: &mut D, args: &BeginFrameArgs);
        fn OnBeginImplFrameDeadline(&self, host: &mut D);
        fn DidFinishImplFrame(&self);
        fn WillDraw(&mut self, host: &mut D);
        fn TickAnimations(&mut self, host: &mut D, time: TimeTicks);
        fn DidImplSideInvalidate(&mut self, host: &mut D);
        fn DidCommit(&mut self, host: &mut D);
        fn DidActivatePendingTree(&mut self, host: &mut D);
        fn ProcessCommitDeltas(
            &mut self,
            host: &mut D,
            data: &mut CompositorCommitData,
            mutator: Option<&MutatorHost>,
            next_bmf: bool,
        );
        fn WillShutdown(&mut self);

        fn RootLayerStateMayHaveChanged(&self, host: &mut D);
        fn ScrollOffsetAnimationFinished(&mut self, host: &mut D, id: ElementId);
        fn ElasticOverscrollAnimationFinished(&mut self, host: &mut D, finished_id: ElementId);
        fn SetPrefersReducedMotion(&mut self, reduced: bool);
        fn set_external_pinch_gesture_active(&mut self, active: bool);

        fn View(&self) -> InputHandlerView<'_>;
        fn IsCurrentlyScrolling(&self, host: &mut D) -> bool;
        fn GetActivelyScrollingType(&self, host: &mut D) -> ActivelyScrollingType;
        fn IsCurrentScrollMainRepainted(&self, host: &mut D) -> bool;
        fn HasQueuedInput(&self) -> bool;
        fn HasHostSampledScroll(&self) -> bool;
        fn IsHandlingTouchSequence(&self) -> bool;
        fn pinch_gesture_active(&self) -> bool;

        fn RegistrationAndView(
            &mut self,
        ) -> (&mut (dyn IScrollbarRegistration + 'static), InputHandlerView<'_>);
        fn RunAutoscrollTask(&mut self, token: AutoscrollTask, host: &mut D);
    }
}

// Kept: cc::InputHandler entry points called by blink::InputHandlerProxy.
input_interface! {
    IInputHandler: IInputDelegateForCompositor {
        fn BindToProxy(&mut self, host: &mut D, client: Arc<InputHandlerClient>);
        fn NotifyInputEvent(&self, host: &mut D, fling: bool);
        fn SetNeedsAnimateInput(&self, host: &mut D);
        fn HasBlockingWheelEventHandlerAt(&self, host: &mut D, point: Point) -> bool;
        // cc/input/input_handler.cc:947-950.
        fn GetEventListenerProperties(&self, host: &mut D, class: EventListenerClass) -> EventListenerProperties;
        fn EventListenerTypeForTouchStartOrMoveAt(
            &self,
            host: &mut D,
            rect: Rect,
            action: Option<&mut TouchAction>,
        ) -> TouchStartOrMoveEventListenerType;

        fn RootScrollBegin(
            &mut self,
            host: &mut D,
            state: &mut ScrollState,
            input: ScrollInputType,
        ) -> ScrollStatus;
        fn ScrollBeginWithElasticOverscroll(
            &mut self,
            host: &mut D,
            state: &mut ScrollState,
            input: ScrollInputType,
            synthetic: bool,
        ) -> ScrollStatus;
        fn ScrollUpdateWithElasticOverscroll(
            &mut self,
            host: &mut D,
            state: ScrollState,
            delayed_by: TimeDelta,
            event_timestamp: TimeTicks,
        ) -> InputHandlerScrollResult;
        fn ScrollUpdateWithFlingStep(
            &mut self,
            host: &mut D,
            state: ScrollState,
            delayed_by: TimeDelta,
            event_timestamp: TimeTicks,
            step: Option<TouchFlingStep>,
        ) -> (InputHandlerScrollResult, bool);
        fn ScrollEnd(
            &mut self,
            host: &mut D,
            snap: bool,
            compensated: Option<ScrollVector>,
        ) -> InputHandlerScrollEndResult;
        fn ScrollEndWithElasticOverscroll(
            &mut self,
            host: &mut D,
            snap: bool,
            compensated: Option<ScrollVector>,
            event_timestamp: TimeTicks,
            phase_source: ScrollPhaseSource,
        ) -> InputHandlerScrollEndResult;
        fn RecordScrollBegin(
            &mut self,
            host: &mut D,
            input: ScrollInputType,
            state: ScrollBeginThreadState,
        );
        fn RecordScrollEnd(&mut self, host: &mut D, input: ScrollInputType);

        fn TouchContact(
            &mut self,
            host: &mut D,
            down: bool,
            time: TimeTicks,
            widget_scale: Option<f32>,
        ) -> bool;
        fn ConfigureHostPan(&mut self, host: &mut D, scale: Option<f32>) -> bool;
        fn HostPanEnd(&self, host: &mut D, widget_scale: f32) -> Option<TouchPanEnd>;
        fn PinchGestureBegin(&mut self, host: &mut D, anchor: Point, source: ScrollInputType);
        fn PinchGestureUpdate(&mut self, host: &mut D, magnify: f32, anchor: Point);
        fn PinchGestureEnd(&mut self, host: &mut D, anchor: Point);
        fn set_force_smooth_wheel_scrolling_for_testing(&mut self, enabled: bool);
    }
}
