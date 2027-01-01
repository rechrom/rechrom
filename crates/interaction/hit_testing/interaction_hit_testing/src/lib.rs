//! LocalFrame hit-test assembly over borrowed DOM, Layout and Paint owners.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/layout/layout_view.cc:123-231, core/input/event_handler.cc:384-447.
#![allow(non_snake_case)]

pub use interaction_hit_testing_core::{core, frame, platform, resident, ui};
mod page;
pub use interaction_hit_testing_core::prepared;
mod touch;
pub use frame::FrameHostBinding;
pub use interaction_fragment_hit_testing::FragmentHitTestEngine;
pub use interaction_hit_test_traversal::HitTestTraversalEngine;
pub use interaction_touch_adjustment as touch_adjustment;
pub use page::{FrameScrollError, HitTestingEngine};
pub use resident::traversal::{
    FragmentEntry, FragmentHitTest, HitTestEngines, HitTestTraversal, IFragmentHitTestEngine,
    IHitTestTraversalEngine, TraversalHitResult,
};
pub use touch::{BestTouchAdjustment, ITouchAdjustmentClient};
pub use touch_adjustment::{ITouchAdjustmentEngine, TouchAdjustmentEngine, TouchAdjustmentQuery};
