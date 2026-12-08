//! The frame view's resident hit test as FrameSelection and
//! SelectionController read it (frame_selection.cc Contains,
//! selection_controller.cc frame_->GetEventHandler().HitTestResultAtLocation,
//! visible_units.cc:490-505 PositionForContentsPoint), over the frame's
//! FrameHost: the LayoutView::HitTest lifecycle barrier (PrePaintClean of the
//! local root) first, outside any view, then the prepared hit test over one
//! borrowed FrameView. The local root hit-tests into child frame content;
//! a child frame's queries stay in that frame.
use std::rc::Rc;

use interaction_editing::core::editing::editing_behavior::InteractionTextSettings;
use interaction_editing::core::editing::frame_selection_positions::{
    PointerHitResult, SelectionFrameView,
};
use interaction_editing::core::editing::local_frame_selection::PageFrameSelectionHost;
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;

use crate::frame_host::{FrameHostBinding, LifecycleTarget};
use crate::hit_testing_unit::frame_hit_test::WithPreparedHitTest;

pub(crate) struct FrameViewSelection {
    frame: FrameHostBinding,
    /// Settings::GetEditingBehaviorType and the UI locale, through the
    /// frame's selection host.
    settings: Rc<dyn PageFrameSelectionHost>,
}

impl FrameViewSelection {
    pub(crate) fn new(frame: FrameHostBinding, settings: Rc<dyn PageFrameSelectionHost>) -> Rc<Self> {
        Rc::new(Self { frame, settings })
    }

    /// LayoutView::HitTest of the frame; `in_local_frame` keeps the local
    /// root's query out of child frame content.
    fn Query(
        &self,
        location: HitTestLocation,
        request: u32,
        in_local_frame: bool,
    ) -> Result<PointerHitResult, String> {
        self.frame
            .UpdateLifecycle(LifecycleTarget::PrePaintClean)
            .map_err(|error| format!("{error:?}"))?;
        let settings = self.settings.InteractionTextSettings();
        self.frame
            .ReadView(|view| {
                let local = in_local_frame || !view.IsMainFrame();
                WithPreparedHitTest(view, settings.as_ref(), |query| {
                    if local {
                        query.HitTestInLocalFrame(location, request)
                    } else {
                        query.HitTest(location, request)
                    }
                })
            })
            .map_err(|error| format!("{error:?}"))?
            .map_err(|error| format!("{error:?}"))?
            .map(|hit| hit.result)
            .map_err(|error| format!("{error:?}"))
    }
}

impl SelectionFrameView for FrameViewSelection {
    fn TextSettings(&self) -> Option<InteractionTextSettings> {
        self.settings.InteractionTextSettings()
    }
    // The selection reads only the hit test; the view facts stay unset, as
    // the pointer-geometry selection view this replaces answered them.
    fn HasView(&self) -> bool {
        false
    }
    fn ConvertFromRootFrame(&self, _: (f64, f64)) -> Option<(f64, f64)> {
        None
    }
    fn HitTest(&self, location: HitTestLocation, request: u32) -> Result<PointerHitResult, String> {
        self.Query(location, request, false)
    }
    fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        request: u32,
    ) -> Result<PointerHitResult, String> {
        self.Query(location, request, true)
    }
}
