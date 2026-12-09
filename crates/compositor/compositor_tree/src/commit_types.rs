//! Typed boundaries for commit payload members owned outside the translated
//! compositor-core source set.

use std::sync::Arc;

/// `cc::SwapPromise` remains an owned promise whose implementation is supplied
/// by the embedder that consumes compositor commits.
// Kept: cc::SwapPromise virtual, impl by its owners in the compositor family
pub trait SwapPromise: Send {}

/// The animated-image frame indices ImageAnimationController::GatherFrameIndexes
/// produces (cc/trees/compositor_commit_data.h: base::flat_map<PaintImage::Id,
/// PaintImage::FrameIndex>), carried through the compositor commit.
pub type SharedAnimatedImageFrameIndexMap =
    Arc<std::collections::BTreeMap<image_resource::PaintImageId, usize>>;

// Source vocabulary: cc/trees/layer_tree_host_delegate.h:62-68.
pub type ManipulationInfo = u32;
pub const kManipulationInfoNone: ManipulationInfo = 0;
pub const kManipulationInfoWheel: ManipulationInfo = 1 << 0;
pub const kManipulationInfoTouch: ManipulationInfo = 1 << 1;
pub const kManipulationInfoPrecisionTouchPad: ManipulationInfo = 1 << 2;
pub const kManipulationInfoPinchZoom: ManipulationInfo = 1 << 3;
pub const kManipulationInfoScrollbar: ManipulationInfo = 1 << 4;

pub type ActiveFrameSequenceTrackers = u16;
pub type BeginMainFrameReasons = u16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BeginMainFrameTraceId(pub u64);

