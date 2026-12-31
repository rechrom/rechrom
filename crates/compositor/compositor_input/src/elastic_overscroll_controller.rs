//! Source-aligned elastic overscroll state machine.
//!
//! Source:
//! third_party/blink/renderer/platform/widget/input/elastic_overscroll_controller.{h,cc}
//! third_party/blink/renderer/platform/widget/input/elastic_overscroll_controller_exponential.cc

use crate::{
    touch_overscroll::{TouchFlingStep, TouchOverscroll},
    compositor_input_interfaces::CompositorDelegateForInput,
    input_handler_types::InputHandlerScrollResult, overscroll_behavior::OverscrollBehavior,
    scroll_elasticity_helper::ScrollElasticityHelperImpl,
};
use scroll_animation::{TimeDelta, TimeTicks};
use compositor_tree::{geometry::Vector2dF, ElementId};
use std::collections::BTreeMap;

const SCROLL_VELOCITY_ZEROING_TIMEOUT_SECONDS: f64 = 0.10;
const MINIMUM_DELTA_BEFORE_STRETCH: f32 = 10.0;
const RUBBERBAND_STIFFNESS: f32 = 20.0;
const RUBBERBAND_AMPLITUDE: f32 = 0.31;
const RUBBERBAND_PERIOD: f32 = 1.6;

// The cc::ScrollElasticityHelper (cc/input/scroll_elasticity_helper.h:50-85)
// Blink ElasticOverscrollController calls: InputHandler lends its one
// ScrollElasticityHelperImpl with the delegate that owns the trees, for the
// synchronous call only.
pub struct ElasticContext<'a, D: CompositorDelegateForInput> {
    pub host: &'a mut D,
    pub helper: &'a mut Box<ScrollElasticityHelperImpl>,
}

impl<D: CompositorDelegateForInput> ElasticContext<'_, D> {
    fn constrain_overscroll_delta(&mut self, id: ElementId, delta: Vector2dF) -> Vector2dF {
        self.host.ConstrainOverscrollDelta(self.helper, id, &delta)
    }
    fn is_user_overscrollable(&mut self, id: ElementId) -> bool {
        self.host.IsUserOverscrollable(self.helper, id)
    }
    fn stretch_amount(&mut self, id: ElementId) -> Vector2dF {
        self.host.StretchAmount(self.helper, id)
    }
    fn set_stretch_amount(&mut self, id: ElementId, amount: Vector2dF) {
        self.host.SetStretchAmount(self.helper, id, &amount)
    }
    fn scroll_offset(&mut self, id: ElementId) -> compositor_tree::geometry::PointF {
        self.host.ElasticScrollOffset(self.helper, id)
    }
    fn max_scroll_offset(&mut self, id: ElementId) -> compositor_tree::geometry::PointF {
        self.host.ElasticMaxScrollOffset(self.helper, id)
    }
    fn scroll_by(&mut self, id: ElementId, delta: Vector2dF) {
        self.host.ElasticScrollBy(self.helper, id, &delta)
    }
    fn touch_extent(&mut self, id: ElementId) -> Vector2dF {
        let max = self.max_scroll_offset(id);
        let size = self.host.ElasticScrollBoundsInWidget(self.helper, id);
        Vector2dF::new(
            if max.x() > 0. { size.x() } else { 0. },
            if max.y() > 0. { size.y() } else { 0. },
        )
    }
    fn request_one_begin_frame(&mut self) {
        self.host.ElasticRequestOneBeginFrame(self.helper)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Inactive,
    ActiveScroll,
    MomentumScroll,
    MomentumAnimated,
}

#[derive(Clone, Debug)]
struct OverscrollEntry {
    touch: Option<TouchOverscroll>,
    target_scroller_id: ElementId,
    momentum_animation_start_time: TimeTicks,
    state: State,
    pending_overscroll_delta: Vector2dF,
    scroll_velocity: Vector2dF,
    last_scroll_event_timestamp: TimeTicks,
    stretch_scroll_force: Vector2dF,
    received_overscroll_update: bool,
    overscroll_behavior: OverscrollBehavior,
    momentum_animation_initial_stretch: Vector2dF,
    momentum_animation_initial_velocity: Vector2dF,
    is_in_momentum_phase: bool,
}

impl OverscrollEntry {
    fn new(target_scroller_id: ElementId) -> Self {
        Self {
            touch: None,
            target_scroller_id,
            momentum_animation_start_time: TimeTicks::default(),
            state: State::Inactive,
            pending_overscroll_delta: Vector2dF::default(),
            scroll_velocity: Vector2dF::default(),
            last_scroll_event_timestamp: TimeTicks::default(),
            stretch_scroll_force: Vector2dF::default(),
            received_overscroll_update: false,
            overscroll_behavior: OverscrollBehavior::default(),
            momentum_animation_initial_stretch: Vector2dF::default(),
            momentum_animation_initial_velocity: Vector2dF::default(),
            is_in_momentum_phase: false,
        }
    }
}

#[derive(Default)]
pub struct ElasticOverscrollController {
    entries: BTreeMap<ElementId, OverscrollEntry>,
}

impl ElasticOverscrollController {
    pub fn can_overscroll<D: CompositorDelegateForInput>(
        &self,
        context: &mut ElasticContext<'_, D>,
        id: ElementId,
    ) -> bool {
        id.IsValid() && context.is_user_overscrollable(id)
    }

    pub fn observe_scroll_begin<D: CompositorDelegateForInput>(
        &mut self,
        context: &mut ElasticContext<'_, D>,
        id: ElementId,
        enter_momentum: bool,
        leave_momentum: bool,
        direct: bool,
    ) {
        if !self.can_overscroll(context, id) {
            return;
        }
        let entry = self
            .entries
            .entry(id)
            .or_insert_with(|| OverscrollEntry::new(id));
        entry.received_overscroll_update = false;
        entry.overscroll_behavior = OverscrollBehavior::default();
        if enter_momentum {
            if entry.state == State::Inactive {
                entry.state = State::MomentumScroll;
            }
        } else if leave_momentum {
            entry.touch = direct.then(TouchOverscroll::default);
            entry.scroll_velocity = Vector2dF::default();
            entry.last_scroll_event_timestamp = TimeTicks::default();
            entry.state = State::ActiveScroll;
            entry.pending_overscroll_delta = Vector2dF::default();
        }
    }

    pub fn configure_pan(&mut self, id: ElementId, scale: f32) {
        if let Some(touch) = self.entries.get_mut(&id).and_then(|e| e.touch.as_mut()) {
            touch.widget_scale = Some(scale.into());
        }
    }

    pub(super) fn is_touch_held(&self, id: ElementId) -> bool {
        self.entries
            .get(&id)
            .and_then(|entry| entry.touch.as_ref())
            .is_some_and(|touch| touch.held)
    }

    // A touch can arrest a return before GestureScrollBegin, including a
    // tap which never turns into a drag. A new pan adopts the held position.
    pub fn touch_contact<D: CompositorDelegateForInput>(
        &mut self,
        context: &mut ElasticContext<'_, D>,
        down: bool,
        time: TimeTicks,
        widget_scale: Option<f32>,
    ) -> bool {
        let mut caught = false;
        for (&id, entry) in &mut self.entries {
            let Some(touch) = &mut entry.touch else { continue };
            if down && touch.moving() {
                // A tap can catch and release a spring without a pan begin.
                // Use the widget grid even when the tree's device scale is 1.
                caught |= touch.catch(widget_scale);
                entry.state = State::ActiveScroll;
            } else if !down && !touch.ended {
                // GestureScrollEnd can arrive later with the older hardware
                // timestamp. Only a stationary return starts at this lift.
                if touch.widget_scale.is_some() {
                    touch.lift_time = Some(time);
                }
                if touch.held {
                    touch.release(context.stretch_amount(id), time);
                    entry.state = State::MomentumAnimated;
                    context.request_one_begin_frame();
                }
            }
        }
        caught
    }

    pub fn unwind_touch<D: CompositorDelegateForInput>(
        &mut self,
        context: &mut ElasticContext<'_, D>,
        id: ElementId,
        delta: Vector2dF,
        step: Option<TouchFlingStep>,
    ) -> Vector2dF {
        let Some(touch) = self.entries.get_mut(&id).and_then(|entry| entry.touch.as_mut()) else {
            return delta;
        };
        if touch.held {
            return Vector2dF::default();
        }
        let old = context.stretch_amount(id);
        if old.IsZero() && step.is_none() && !touch.has_raw_drag() {
            return delta;
        }
        let mut stretch = old;
        let remaining = touch.unwind(&mut stretch, delta, context.touch_extent(id), step);
        if stretch != old {
            context.set_stretch_amount(id, stretch);
        }
        remaining
    }

    pub fn observe_scroll_update<D: CompositorDelegateForInput>(
        &mut self,
        context: &mut ElasticContext<'_, D>,
        id: ElementId,
        event_delta: Vector2dF,
        result: &mut InputHandlerScrollResult,
        event_timestamp: TimeTicks,
        has_momentum: bool,
        step: Option<TouchFlingStep>,
    ) -> bool {
        if !self.can_overscroll(context, id) {
            return false;
        }
        let entry = self
            .entries
            .entry(id)
            .or_insert_with(|| OverscrollEntry::new(id));
        if entry.state == State::Inactive
            || (entry.state == State::MomentumAnimated && entry.touch.is_none())
        {
            return false;
        }
        if !entry.received_overscroll_update && !result.unused_scroll_delta.IsZero() {
            entry.overscroll_behavior = result.overscroll_behavior;
            entry.received_overscroll_update = true;
        }
        if let Some(touch) = &mut entry.touch {
            if touch.held || (result.unused_scroll_delta.IsZero() && step.is_none()) {
                return false;
            }
            let mut excess = context.constrain_overscroll_delta(id, result.unused_scroll_delta);
            let old = context.stretch_amount(id);
            if excess.IsZero() && old.IsZero() && !touch.has_raw_drag() {
                return false;
            }
            Self::filter_edges(context, id, entry.overscroll_behavior, &mut excess);
            let (stretch, transferred) = touch.update(
                old, event_delta, excess, context.touch_extent(id), event_timestamp, step,
            );
            if browser_tracing::enabled() {
                browser_tracing::instant("input", "TouchOverscroll", &[
                    ("unused_y", excess.y() as f64),
                    ("stretch_y", stretch.y() as f64),
                    ("transferred", transferred as u8 as f64),
                ]);
            }
            if stretch != old {
                context.set_stretch_amount(id, stretch);
                result.did_scroll = true;
            }
            if touch.moving() {
                entry.state = State::MomentumAnimated;
                context.request_one_begin_frame();
            }
            return transferred;
        }
        // Source: ElasticOverscrollController::ObserveScrollUpdate. macOS can
        // deliver the first momentum sample only a few milliseconds after the
        // last finger sample with a much larger delta. Treating that phase
        // boundary as an ordinary velocity sample gives the rubber-band a
        // bogus launch velocity and makes the page snap at a scroll edge.
        if !has_momentum || entry.is_in_momentum_phase {
            Self::update_velocity(context, entry, event_delta, event_timestamp);
        }
        entry.is_in_momentum_phase = has_momentum;
        Self::overscroll(context, entry, result.unused_scroll_delta, event_delta);
        if has_momentum && !context.stretch_amount(id).IsZero() {
            Self::enter_momentum_animated(context, entry, event_timestamp);
        }
        false
    }

    pub fn observe_scroll_end<D: CompositorDelegateForInput>(
        &mut self,
        context: &mut ElasticContext<'_, D>,
        id: ElementId,
        event_timestamp: TimeTicks,
        at_rest: bool,
    ) {
        if !self.can_overscroll(context, id) {
            return;
        }
        let Some(entry) = self.entries.get_mut(&id) else {
            return;
        };
        if let Some(touch) = &mut entry.touch {
            if !touch.held {
                touch.release(context.stretch_amount(id), event_timestamp);
                if touch.moving() {
                    entry.state = State::MomentumAnimated;
                    context.request_one_begin_frame();
                } else {
                    Self::enter_inactive(entry);
                }
            }
            return;
        }
        if entry.state == State::MomentumAnimated || entry.state == State::Inactive {
            return;
        }
        if context.stretch_amount(id).IsZero() {
            Self::enter_inactive(entry);
        } else {
            // Blink elastic_overscroll_controller.cc:128-139,190-207,344-347.
            // An idle end has no release velocity. Reusing the last wheel
            // sample here would launch a second outward motion after a pause.
            if at_rest {
                entry.scroll_velocity = Vector2dF::default();
            }
            Self::enter_momentum_animated(context, entry, event_timestamp);
        }
    }

    pub fn animate<D: CompositorDelegateForInput>(
        &mut self,
        context: &mut ElasticContext<'_, D>,
        time: TimeTicks,
    ) -> Vec<ElementId> {
        let mut is_animating = false;
        let mut finished = Vec::new();
        for (&id, entry) in &mut self.entries {
            if entry.state != State::MomentumAnimated {
                continue;
            }
            if let Some(touch) = &mut entry.touch {
                let old = context.stretch_amount(id);
                let stretch = touch.sample(time, old);
                if stretch != old {
                    context.set_stretch_amount(id, stretch);
                }
                if touch.moving() {
                    is_animating = true;
                } else if touch.ended {
                    finished.push(id);
                    Self::enter_inactive(entry);
                } else {
                    // A diagonal fling can still be scrolling its other axis.
                    entry.state = State::MomentumScroll;
                }
                continue;
            }
            let elapsed = time - entry.momentum_animation_start_time;
            let elapsed = if elapsed.is_negative() {
                TimeDelta::default()
            } else {
                elapsed
            };
            let new_stretch = Self::stretch_amount_for_time(entry, elapsed);
            if new_stretch.x().abs() < 1.0 && new_stretch.y().abs() < 1.0 {
                context.set_stretch_amount(id, Vector2dF::default());
                finished.push(id);
                Self::enter_inactive(entry);
                continue;
            }
            entry.stretch_scroll_force = Self::accumulated_overscroll(new_stretch);
            context.set_stretch_amount(id, new_stretch);
            is_animating = true;
        }
        self.entries
            .retain(|_, entry| entry.state != State::Inactive);
        if is_animating {
            context.request_one_begin_frame();
        }
        finished
    }

    pub fn reconcile_stretch_and_scroll<D: CompositorDelegateForInput>(
        &mut self,
        context: &mut ElasticContext<'_, D>,
    ) {
        for (&id, entry) in &mut self.entries {
            let stretch = context.stretch_amount(id);
            if stretch.IsZero() {
                continue;
            }
            let offset = context.scroll_offset(id);
            let max = context.max_scroll_offset(id);
            let mut adjustment = Vector2dF::default();
            if stretch.x() < 0.0 && offset.x() > 0.0 {
                adjustment.set_x((-stretch.x()).min(offset.x()));
            }
            if stretch.x() > 0.0 && offset.x() < max.x() {
                adjustment.set_x((-stretch.x()).max(offset.x() - max.x()));
            }
            if stretch.y() < 0.0 && offset.y() > 0.0 {
                adjustment.set_y((-stretch.y()).min(offset.y()));
            }
            if stretch.y() > 0.0 && offset.y() < max.y() {
                adjustment.set_y((-stretch.y()).max(offset.y() - max.y()));
            }
            if adjustment.IsZero() {
                continue;
            }
            let new_stretch = stretch + adjustment;
            context.scroll_by(id, Self::scale(adjustment, -1.0));
            context.set_stretch_amount(id, new_stretch);
            if let Some(touch) = &mut entry.touch {
                // The scrollable range changed during a return. Don't restore
                // displacement that was just absorbed by ordinary scrolling.
                touch.reconcile(adjustment);
            } else if entry.state == State::ActiveScroll {
                entry.stretch_scroll_force = Self::accumulated_overscroll(new_stretch);
            }
        }
    }

    fn update_velocity<D: CompositorDelegateForInput>(
        context: &mut ElasticContext<'_, D>,
        entry: &mut OverscrollEntry,
        event_delta: Vector2dF,
        timestamp: TimeTicks,
    ) {
        let adjusted = context.constrain_overscroll_delta(entry.target_scroller_id, event_delta);
        let seconds = (timestamp - entry.last_scroll_event_timestamp).InSecondsF();
        entry.scroll_velocity =
            if seconds > 0.0 && seconds < SCROLL_VELOCITY_ZEROING_TIMEOUT_SECONDS {
                Vector2dF::new(adjusted.x() / seconds as f32, adjusted.y() / seconds as f32)
            } else {
                Vector2dF::default()
            };
        entry.last_scroll_event_timestamp = timestamp;
    }

    fn filter_edges<D: CompositorDelegateForInput>(
        context: &mut ElasticContext<'_, D>,
        id: ElementId,
        behavior: OverscrollBehavior,
        adjusted: &mut Vector2dF,
    ) {
        let offset = context.scroll_offset(id);
        let max = context.max_scroll_offset(id);
        if !Self::pinned(offset.x(), max.x(), adjusted.x()) {
            adjusted.set_x(0.0);
        }
        if !Self::pinned(offset.y(), max.y(), adjusted.y()) {
            adjusted.set_y(0.0);
        }
        if !behavior.HasXLocalBorderEffects() {
            adjusted.set_x(0.0);
        }
        if !behavior.HasYLocalBorderEffects() {
            adjusted.set_y(0.0);
        }
    }

    fn overscroll<D: CompositorDelegateForInput>(
        context: &mut ElasticContext<'_, D>,
        entry: &mut OverscrollEntry,
        overscroll_delta: Vector2dF,
        event_delta: Vector2dF,
    ) {
        let id = entry.target_scroller_id;
        let mut adjusted = context.constrain_overscroll_delta(id, overscroll_delta);
        if !context.is_user_overscrollable(id) {
            adjusted = Vector2dF::default();
        }
        if adjusted.IsZero() {
            return;
        }
        adjusted += entry.pending_overscroll_delta;
        entry.pending_overscroll_delta = Vector2dF::default();
        if event_delta.y().abs() >= event_delta.x().abs() {
            adjusted.set_x(0.0);
        } else {
            adjusted.set_y(0.0);
        }
        Self::filter_edges(context, id, entry.overscroll_behavior, &mut adjusted);
        let old_stretch = context.stretch_amount(id);
        let mut force_delta = Vector2dF::default();
        if old_stretch.x() != 0.0 || adjusted.x().abs() >= MINIMUM_DELTA_BEFORE_STRETCH {
            force_delta.set_x(adjusted.x());
        } else {
            entry.pending_overscroll_delta.set_x(adjusted.x());
        }
        if old_stretch.y() != 0.0 || adjusted.y().abs() >= MINIMUM_DELTA_BEFORE_STRETCH {
            force_delta.set_y(adjusted.y());
        } else {
            entry.pending_overscroll_delta.set_y(adjusted.y());
        }
        if force_delta.IsZero() {
            return;
        }
        entry.stretch_scroll_force += force_delta;
        context.set_stretch_amount(
            id,
            Self::stretch_for_accumulated(entry.stretch_scroll_force),
        );
    }

    fn enter_inactive(entry: &mut OverscrollEntry) {
        entry.state = State::Inactive;
        entry.stretch_scroll_force = Vector2dF::default();
    }

    fn enter_momentum_animated<D: CompositorDelegateForInput>(
        context: &mut ElasticContext<'_, D>,
        entry: &mut OverscrollEntry,
        timestamp: TimeTicks,
    ) {
        entry.state = State::MomentumAnimated;
        let stretch = context.stretch_amount(entry.target_scroller_id);
        if stretch.IsZero() {
            return;
        }
        entry.momentum_animation_start_time = timestamp;
        entry.momentum_animation_initial_stretch = stretch;
        entry.momentum_animation_initial_velocity = entry.scroll_velocity;
        if entry.momentum_animation_initial_velocity.y().abs()
            >= entry.momentum_animation_initial_velocity.x().abs()
        {
            entry.momentum_animation_initial_velocity.set_x(0.0);
        }
        let max = context.max_scroll_offset(entry.target_scroller_id);
        if max.x() <= 0.0 {
            entry.momentum_animation_initial_velocity.set_x(0.0);
        }
        if max.y() <= 0.0 {
            entry.momentum_animation_initial_velocity.set_y(0.0);
        }
        context.request_one_begin_frame();
    }

    fn pinned(offset: f32, max: f32, direction: f32) -> bool {
        if direction < 0.0 {
            offset <= 0.0
        } else if direction > 0.0 {
            offset >= max
        } else {
            false
        }
    }

    fn stretch_amount_for_time(entry: &OverscrollEntry, elapsed: TimeDelta) -> Vector2dF {
        let seconds = elapsed.InSecondsF() as f32;
        let damping = ((-seconds * RUBBERBAND_STIFFNESS) / RUBBERBAND_PERIOD).exp();
        let velocity = Self::scale(
            entry.momentum_animation_initial_velocity,
            seconds * RUBBERBAND_AMPLITUDE,
        );
        Self::round_vector(Self::scale(
            entry.momentum_animation_initial_stretch + velocity,
            damping,
        ))
    }

    fn stretch_for_accumulated(force: Vector2dF) -> Vector2dF {
        Self::round_vector(Self::scale(force, 1.0 / RUBBERBAND_STIFFNESS.max(1.0)))
    }

    fn accumulated_overscroll(stretch: Vector2dF) -> Vector2dF {
        Self::round_vector(Self::scale(stretch, RUBBERBAND_STIFFNESS))
    }

    fn round_vector(value: Vector2dF) -> Vector2dF {
        Vector2dF::new(value.x().round(), value.y().round())
    }

    fn scale(value: Vector2dF, factor: f32) -> Vector2dF {
        Vector2dF::new(value.x() * factor, value.y() * factor)
    }
}
