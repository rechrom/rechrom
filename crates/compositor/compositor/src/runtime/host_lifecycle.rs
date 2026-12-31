//! External scheduler/delegate endpoint for the resident impl Host.
//!
//! Chromium correspondence:
//! - cc/trees/layer_tree_host_impl.cc delegate calls in PrepareTiles,
//!   NotifyReadyToActivate, NotifyReadyToDraw and draw scheduling
//! - cc/trees/layer_tree_host_impl.h LayerTreeHostImpl::Delegate contract
//!
//! This endpoint records only typed calls to the Page-local Engine scheduler.
//! It cannot recover a Host, tree, TileManager or Page. The Engine drains the
//! FIFO after the current canonical Host call has released all live borrows.
//!
//! LayerTreeHostImpl has one `delegate_` (its ProxyImpl), and this queue
//! belongs to that one Engine, so effects carry no delegate identity.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TilePreparation {
    SetNeedsPrepareTiles,
    DidPrepareTiles,
}

#[derive(Clone)]
pub(crate) enum HostLifecycleEffect {
    NotifyReadyToActivate,
    NotifyReadyToDraw,
    TilePreparation(TilePreparation),
    /// ProxyImpl::SetNeedsCommitOnImplThread (proxy_impl.cc:567-574). Its
    /// BeginMainFrameReason only feeds BeginMainFrameAndCommitState::reason,
    /// a metrics field that is not translated (layerize_commit proxy.rs).
    SetNeedsCommit,
    RenewTreePriority,
    SetHasActiveThreadedScroll {
        active: bool,
    },
    SetWaitingForScrollEvent {
        waiting: bool,
    },
    SetDeferBeginMainFrameFromImpl {
        defer: bool,
    },
    SetNeedsOneBeginImplFrame,
    SetNeedsRedraw,
    SetNeedsImplSideInvalidation {
        needs_first_draw_on_activation: bool,
    },
    DidReceiveCompositorFrameAck,
    OnDrawForLayerTreeFrameSink {
        resourceless: bool,
        skip: bool,
    },
    /// VideoFrameController::DidDrawFrame (layer_tree_host_impl.cc:3430-3432).
    /// Not wired: no video frame controller is registered with the Host.
    VideoFrameControllerDidDrawFrame,
    ImageDecodeRequestFinished {
        request_id: i32,
        speculative: bool,
        succeeded: bool,
    },
    ClearHistory,
    /// ProxyImpl::DidObserveFirstScrollDelay posts
    /// ProxyMain::DidObserveFirstScrollDelay (proxy_impl.cc:768-777). Not
    /// wired: ImplToMain has no such task yet.
    FirstScrollDelay,
    ReturnResource {
        resource: crate::runtime::resources::RasterReturnedResource,
    },
    /// AsyncLayerTreeFrameSink::NotifyNewLocalSurfaceIdExpectedWhilePaused
    /// (async_layer_tree_frame_sink.cc:404-407) messages Viz's
    /// CompositorFrameSinkSupport. Not wired: the frame sink has no channel
    /// to Viz besides the moved frames.
    NewLocalSurfaceIdExpectedWhilePaused,
}

#[derive(Clone, Default)]
pub(crate) struct HostLifecycleEffects(Arc<Mutex<VecDeque<HostLifecycleEffect>>>);
impl HostLifecycleEffects {
    fn Push(&self, effect: HostLifecycleEffect) {
        self.0
            .lock()
            .expect("impl lifecycle effect queue")
            .push_back(effect);
    }

    pub(crate) fn Pop(&self) -> Option<HostLifecycleEffect> {
        self.0
            .lock()
            .expect("impl lifecycle effect queue")
            .pop_front()
    }

    pub(crate) fn IsEmpty(&self) -> bool {
        self.0
            .lock()
            .expect("impl lifecycle effect queue")
            .is_empty()
    }
}

// Only the state the Engine reads synchronously; the scheduling flags
// themselves live in the Scheduler state machine, as in ProxyImpl.
struct HostLifecycleState {
    inside_draw: bool,
    redraw_sequence: u64,
    waiting_for_scroll_event: bool,
}

pub(crate) struct HostLifecycle {
    effects: HostLifecycleEffects,
    state: Mutex<HostLifecycleState>,
}

impl HostLifecycle {
    pub(crate) fn new(effects: HostLifecycleEffects) -> Self {
        Self {
            effects,
            state: Mutex::new(HostLifecycleState {
                inside_draw: false,
                redraw_sequence: 0,
                waiting_for_scroll_event: false,
            }),
        }
    }

    pub(crate) fn NotifyReadyToActivate(&self) {
        self.effects.Push(HostLifecycleEffect::NotifyReadyToActivate);
    }

    pub(crate) fn NotifyReadyToDraw(&self) {
        self.effects.Push(HostLifecycleEffect::NotifyReadyToDraw);
    }

    pub(crate) fn DidPrepareTiles(&self) {
        self.effects.Push(HostLifecycleEffect::TilePreparation(
            TilePreparation::DidPrepareTiles,
        ));
    }

    pub(crate) fn SetNeedsPrepareTiles(&self) {
        self.effects.Push(HostLifecycleEffect::TilePreparation(
            TilePreparation::SetNeedsPrepareTiles,
        ));
    }

    // ProxyImpl updates the scheduler synchronously. Take only those
    // callbacks while the scheduler is borrowed for an action. Other host
    // effects remain in FIFO order for the outer owner.
    pub(crate) fn TakeTilePreparation(&self) -> Option<TilePreparation> {
        let mut effects = self.effects.0.lock().expect("impl lifecycle effect queue");
        let index = effects.iter().position(|effect| {
            matches!(effect, HostLifecycleEffect::TilePreparation(_))
        })?;
        let Some(HostLifecycleEffect::TilePreparation(event)) = effects.remove(index) else {
            unreachable!()
        };
        Some(event)
    }

    // WillPrepareTiles has already consumed the request for this action.
    // Updating priorities can enqueue more requests before DidPrepareTiles
    // clears them. Acknowledge those together without re-entering PREPARE_TILES.
    // Leave later requests (or all requests if no work ran) for the outer drain.
    pub(crate) fn TakeCompletedTilePreparation(&self) -> bool {
        let mut effects = self.effects.0.lock().expect("impl lifecycle effect queue");
        let Some(last) = effects.iter().rposition(|effect| {
            matches!(effect, HostLifecycleEffect::TilePreparation(TilePreparation::DidPrepareTiles))
        }) else {
            return false;
        };
        let mut index = 0;
        effects.retain(|effect| {
            let keep = index > last || !matches!(effect, HostLifecycleEffect::TilePreparation(_));
            index += 1;
            keep
        });
        true
    }

    pub(crate) fn SetNeedsCommit(&self) {
        self.effects.Push(HostLifecycleEffect::SetNeedsCommit);
    }

    pub(crate) fn RenewTreePriority(&self) {
        self.effects.Push(HostLifecycleEffect::RenewTreePriority);
    }

    pub(crate) fn SetHasActiveThreadedScroll(&self, active: bool) {
        self.effects
            .Push(HostLifecycleEffect::SetHasActiveThreadedScroll { active });
    }

    pub(crate) fn SetWaitingForScrollEvent(&self, waiting: bool) {
        self.state
            .lock()
            .expect("impl lifecycle state")
            .waiting_for_scroll_event = waiting;
        self.effects
            .Push(HostLifecycleEffect::SetWaitingForScrollEvent { waiting });
    }

    pub(crate) fn waiting_for_scroll_event(&self) -> bool {
        self.state
            .lock()
            .expect("impl lifecycle state")
            .waiting_for_scroll_event
    }

    pub(crate) fn SetDeferBeginMainFrameFromImpl(&self, defer: bool) {
        self.effects
            .Push(HostLifecycleEffect::SetDeferBeginMainFrameFromImpl { defer });
    }

    pub(crate) fn SetNeedsOneBeginImplFrame(&self) {
        self.effects
            .Push(HostLifecycleEffect::SetNeedsOneBeginImplFrame);
    }

    pub(crate) fn SetNeedsRedraw(&self) {
        let mut state = self.state.lock().expect("impl lifecycle state");
        state.redraw_sequence = state.redraw_sequence.wrapping_add(1);
        drop(state);
        self.effects.Push(HostLifecycleEffect::SetNeedsRedraw);
    }

    pub(crate) fn redraw_sequence(&self) -> u64 {
        self.state
            .lock()
            .expect("impl lifecycle state")
            .redraw_sequence
    }

    pub(crate) fn SetNeedsImplSideInvalidation(&self, needs_first_draw_on_activation: bool) {
        self.effects
            .Push(HostLifecycleEffect::SetNeedsImplSideInvalidation {
                needs_first_draw_on_activation,
            });
    }

    pub(crate) fn VideoFrameControllerDidDrawFrame(&self) {
        self.effects
            .Push(HostLifecycleEffect::VideoFrameControllerDidDrawFrame);
    }

    pub(crate) fn ImageDecodeRequestFinished(
        &self,
        request_id: i32,
        speculative: bool,
        succeeded: bool,
    ) {
        self.effects
            .Push(HostLifecycleEffect::ImageDecodeRequestFinished {
                request_id,
                speculative,
                succeeded,
            });
    }

    pub(crate) fn ClearHistory(&self) {
        self.effects.Push(HostLifecycleEffect::ClearHistory);
    }

    pub(crate) fn FirstScrollDelay(&self) {
        self.effects.Push(HostLifecycleEffect::FirstScrollDelay);
    }

    pub(crate) fn ReturnResource(&self, resource: crate::runtime::resources::RasterReturnedResource) {
        self.effects
            .Push(HostLifecycleEffect::ReturnResource { resource });
    }

    pub(crate) fn NewLocalSurfaceIdExpectedWhilePaused(&self) {
        self.effects
            .Push(HostLifecycleEffect::NewLocalSurfaceIdExpectedWhilePaused);
    }

    pub(crate) fn EnterDraw(&self) -> HostDrawScope<'_> {
        let mut state = self.state.lock().expect("impl lifecycle state");
        assert!(!state.inside_draw, "nested HostImpl draw");
        state.inside_draw = true;
        HostDrawScope(self)
    }

    pub(crate) fn IsInsideDraw(&self) -> bool {
        self.state.lock().expect("impl lifecycle state").inside_draw
    }

    pub(crate) fn DidReceiveCompositorFrameAck(&self) {
        self.effects
            .Push(HostLifecycleEffect::DidReceiveCompositorFrameAck);
    }

    pub(crate) fn OnDrawForLayerTreeFrameSink(&self, resourceless: bool, skip: bool) {
        self.effects
            .Push(HostLifecycleEffect::OnDrawForLayerTreeFrameSink { resourceless, skip });
    }
}

pub(crate) struct HostDrawScope<'a>(&'a HostLifecycle);
impl Drop for HostDrawScope<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().expect("impl lifecycle state");
        assert!(state.inside_draw, "HostImpl draw scope state");
        state.inside_draw = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{HostLifecycle, HostLifecycleEffect, HostLifecycleEffects, TilePreparation};

    #[test]
    fn tile_preparation_only_acknowledges_requests_covered_by_the_action() {
        let effects = HostLifecycleEffects::default();
        let lifecycle = HostLifecycle::new(effects.clone());
        lifecycle.SetNeedsPrepareTiles();
        lifecycle.SetNeedsCommit();
        lifecycle.DidPrepareTiles();
        lifecycle.RenewTreePriority();
        lifecycle.SetNeedsPrepareTiles();

        assert!(lifecycle.TakeCompletedTilePreparation());
        assert!(!lifecycle.TakeCompletedTilePreparation());
        assert!(matches!(effects.Pop(), Some(HostLifecycleEffect::SetNeedsCommit)));
        assert!(matches!(effects.Pop(), Some(HostLifecycleEffect::RenewTreePriority)));
        assert!(matches!(
            effects.Pop(),
            Some(HostLifecycleEffect::TilePreparation(TilePreparation::SetNeedsPrepareTiles))
        ));
        assert!(effects.IsEmpty());
    }

    #[test]
    fn tile_preparation_callbacks_are_consumed_once_in_the_current_deadline() {
        let effects = HostLifecycleEffects::default();
        let lifecycle = HostLifecycle::new(effects.clone());
        lifecycle.SetNeedsCommit();
        lifecycle.SetNeedsPrepareTiles();
        lifecycle.RenewTreePriority();
        assert_eq!(
            lifecycle.TakeTilePreparation(),
            Some(TilePreparation::SetNeedsPrepareTiles)
        );

        lifecycle.DidPrepareTiles();
        lifecycle.SetNeedsPrepareTiles();
        assert_eq!(
            lifecycle.TakeTilePreparation(),
            Some(TilePreparation::DidPrepareTiles)
        );
        assert_eq!(
            lifecycle.TakeTilePreparation(),
            Some(TilePreparation::SetNeedsPrepareTiles)
        );
        assert_eq!(lifecycle.TakeTilePreparation(), None);
        assert!(matches!(effects.Pop(), Some(HostLifecycleEffect::SetNeedsCommit)));
        assert!(matches!(effects.Pop(), Some(HostLifecycleEffect::RenewTreePriority)));
        assert!(effects.IsEmpty());
    }
}
