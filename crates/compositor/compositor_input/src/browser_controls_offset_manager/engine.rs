//! A controls engine belongs to one impl sequence. Its client and active
//! tree parameters are borrowed only for the duration of each call.
use super::*;

pub struct BrowserControlsInit<'a> {
    pub params: &'a BrowserControlsParams,
    pub use_snap_animation: bool,
    pub show_threshold: f32,
    pub hide_threshold: f32,
    pub in_viz_process: bool,
}

/// Only scalar values cross into the two frame metadata protocols.
#[derive(Default)]
pub struct BrowserControlsFrame {
    pub top_height: f32,
    pub top_ratio: f32,
    pub bottom_height: f32,
    pub bottom_ratio: f32,
    pub top_min_offset: f32,
    pub bottom_min_offset: f32,
    pub offsets: BrowserControlsOffsetTagModifications,
}

// Kept: cc::BrowserControlsOffsetManager (cc/input/browser_controls_offset_manager.h).
pub trait IBrowserControlsEngine: 'static {
    fn Attach(&mut self, init: BrowserControlsInit<'_>);
    fn Detach(&mut self);
    fn Frame(&self, client: &dyn BrowserControlsOffsetManagerQueries) -> BrowserControlsFrame;
    fn ControlsTopOffset(&self, client: &dyn BrowserControlsOffsetManagerQueries) -> f32;
    fn PredictViewportBoundsDelta(
        &self,
        client: &dyn BrowserControlsOffsetManagerQueries,
        current_bounds_delta: f64,
        scroll_distance: Vector2dF,
    ) -> f64;
    fn TopControlsShownRatioRange(&self) -> (f32, f32);
    fn BottomControlsShownRatioRange(&self) -> (f32, f32);
    fn PullConstraintForMainThread(
        &self,
        out_changed_since_commit: &mut bool,
    ) -> BrowserControlsState;
    fn NotifyConstraintSyncedToMainThread(&mut self);
    fn UpdateBrowserControlsState(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        constraints: BrowserControlsState,
        current: BrowserControlsState,
        animate: bool,
        offset_tag_modifications: Option<&BrowserControlsOffsetTagModifications>,
    );
    fn OnBrowserControlsParamsChanged(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        animate_changes: bool,
    );
    fn ScrollBegin(&mut self, client: &mut dyn BrowserControlsOffsetManagerClient);
    fn ScrollBy(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        pending_delta: &Vector2dF,
        is_inertial: bool,
    ) -> Vector2dF;
    fn ScrollEnd(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        compensated_scroll_delta: &Vector2dF,
    );
    fn PinchBegin(&mut self, client: &mut dyn BrowserControlsOffsetManagerClient);
    fn PinchEnd(&mut self, client: &mut dyn BrowserControlsOffsetManagerClient);
    fn HasAnimation(&self) -> bool;
    fn Animate(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        monotonic_time: TimeTicks,
    ) -> Vector2dF;
    fn ResetAnimations(&mut self, client: &mut dyn BrowserControlsOffsetManagerClient);
}

impl Default for BrowserControlsOffsetManager {
    fn default() -> Self {
        Self::Initialize(0., 0., false, false)
    }
}

impl IBrowserControlsEngine for BrowserControlsOffsetManager {
    fn Attach(&mut self, init: BrowserControlsInit<'_>) {
        *self = Self::Initialize(
            init.show_threshold,
            init.hide_threshold,
            init.in_viz_process,
            init.use_snap_animation,
        );
        self.UpdateOldBrowserControlsParamsFromValues(
            init.params.top_controls_height,
            init.params.top_controls_min_height,
            init.params.bottom_controls_height,
            init.params.bottom_controls_min_height,
        );
    }

    fn Detach(&mut self) {
        *self = Self::default();
    }

    fn Frame(&self, client: &dyn BrowserControlsOffsetManagerQueries) -> BrowserControlsFrame {
        BrowserControlsFrame {
            top_height: self.TopControlsHeight(client),
            top_ratio: self.TopControlsShownRatio(client),
            bottom_height: self.BottomControlsHeight(client),
            bottom_ratio: self.BottomControlsShownRatio(client),
            top_min_offset: self.TopControlsMinHeightOffset(),
            bottom_min_offset: self.BottomControlsMinHeightOffset(),
            offsets: *self.GetOffsetTagModifications(),
        }
    }

    fn ControlsTopOffset(&self, client: &dyn BrowserControlsOffsetManagerQueries) -> f32 {
        BrowserControlsOffsetManager::ControlsTopOffset(self, client)
    }
    fn PredictViewportBoundsDelta(
        &self,
        client: &dyn BrowserControlsOffsetManagerQueries,
        current_bounds_delta: f64,
        scroll_distance: Vector2dF,
    ) -> f64 {
        BrowserControlsOffsetManager::PredictViewportBoundsDelta(
            self,
            client,
            current_bounds_delta,
            scroll_distance,
        )
    }
    fn TopControlsShownRatioRange(&self) -> (f32, f32) {
        BrowserControlsOffsetManager::TopControlsShownRatioRange(self)
    }
    fn BottomControlsShownRatioRange(&self) -> (f32, f32) {
        BrowserControlsOffsetManager::BottomControlsShownRatioRange(self)
    }
    fn PullConstraintForMainThread(
        &self,
        out_changed_since_commit: &mut bool,
    ) -> BrowserControlsState {
        BrowserControlsOffsetManager::PullConstraintForMainThread(self, out_changed_since_commit)
    }
    fn NotifyConstraintSyncedToMainThread(&mut self) {
        BrowserControlsOffsetManager::NotifyConstraintSyncedToMainThread(self)
    }
    fn UpdateBrowserControlsState(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        constraints: BrowserControlsState,
        current: BrowserControlsState,
        animate: bool,
        offset_tag_modifications: Option<&BrowserControlsOffsetTagModifications>,
    ) {
        BrowserControlsOffsetManager::UpdateBrowserControlsState(
            self,
            client,
            constraints,
            current,
            animate,
            offset_tag_modifications,
        )
    }
    fn OnBrowserControlsParamsChanged(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        animate_changes: bool,
    ) {
        BrowserControlsOffsetManager::OnBrowserControlsParamsChanged(self, client, animate_changes)
    }
    fn ScrollBegin(&mut self, client: &mut dyn BrowserControlsOffsetManagerClient) {
        BrowserControlsOffsetManager::ScrollBegin(self, client)
    }
    fn ScrollBy(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        pending_delta: &Vector2dF,
        is_inertial: bool,
    ) -> Vector2dF {
        BrowserControlsOffsetManager::ScrollBy(self, client, pending_delta, is_inertial)
    }
    fn ScrollEnd(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        compensated_scroll_delta: &Vector2dF,
    ) {
        BrowserControlsOffsetManager::ScrollEnd(self, client, compensated_scroll_delta)
    }
    fn PinchBegin(&mut self, client: &mut dyn BrowserControlsOffsetManagerClient) {
        BrowserControlsOffsetManager::PinchBegin(self, client)
    }
    fn PinchEnd(&mut self, client: &mut dyn BrowserControlsOffsetManagerClient) {
        BrowserControlsOffsetManager::PinchEnd(self, client)
    }
    fn HasAnimation(&self) -> bool {
        BrowserControlsOffsetManager::HasAnimation(self)
    }
    fn Animate(
        &mut self,
        client: &mut dyn BrowserControlsOffsetManagerClient,
        monotonic_time: TimeTicks,
    ) -> Vector2dF {
        BrowserControlsOffsetManager::Animate(self, client, monotonic_time)
    }
    fn ResetAnimations(&mut self, client: &mut dyn BrowserControlsOffsetManagerClient) {
        BrowserControlsOffsetManager::ResetAnimations(self, client)
    }
}
