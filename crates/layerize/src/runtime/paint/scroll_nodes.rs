//! Native ScrollPaintPropertyNode reads. ScrollRoot's absent snap payload is
//! its real source constructor state; non-root incomplete output is rejected
//! at PaintInput until the full Layout/Paint scroll payload is available.
use super::*;
use crate::{
    adapter::geometry::{Rect, RectF},
    cc::input::{
        main_thread_scrolling_reason::{MainThreadRepaintReason, MainThreadRepaintReasons},
        overscroll_behavior::{OverscrollBehavior, Type},
        scroll_snap_data::{ScrollSnapType, SnapAxis, SnapContainerData, SnapStrictness},
    },
    runtime::types::PaintSkiaBackend,
};
fn scroll_snap_type(value: paint_artifact::paint_property_tree::PaintScrollSnapType) -> ScrollSnapType {
    use paint_artifact::paint_property_tree::{PaintScrollSnapAxis as Axis, PaintScrollSnapStrictness as S};
    let axis = match value.axis {
        Axis::Both => SnapAxis::kBoth,
        Axis::X => SnapAxis::kX,
        Axis::Y => SnapAxis::kY,
        Axis::Block => SnapAxis::kBlock,
        Axis::Inline => SnapAxis::kInline,
        Axis::Pair => SnapAxis::kPair,
    };
    let strictness = match value.strictness {
        S::Proximity => SnapStrictness::kProximity,
        S::Mandatory => SnapStrictness::kMandatory,
    };
    ScrollSnapType::new(false, axis, strictness)
}
fn rect(p: paint_artifact::PaintRect) -> Rect {
    crate::adapter::geometry::ToEnclosingRect(RectF::new(
        p.x as f32,
        p.y as f32,
        p.width as f32,
        p.height as f32,
    ))
}
// Source: third_party/blink/renderer/platform/graphics/paint/scroll_paint_property_node.h.
// The reads PropertyTreeManager and PaintArtifactCompositor make of the live
// node. Parent, ContainerRect, ContentsRect, UserScrollableHorizontal,
// GetCompositorElementId and CompositedScrollingNotPreferred are the ones
// PaintChunksToCcLayer also reads; they live with those reads in
// conversion_nodes.rs (one definition each).
impl<R: PaintSkiaBackend> ScrollNode<R> {
    pub fn CcNodeId(&self, s: i32) -> i32 {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.cc_node_id(a, s))
    }
    pub fn SetCcNodeId(&self, s: i32, id: i32) {
        paint_artifact::property_cell::with_access(|a| self.node().lifecycle.set_cc_node_id(a, s, id))
    }
    pub fn IsRoot(&self) -> bool {
        read(|a| self.node().Parent(a).is_none())
    }
    pub fn ScrollingContentsCullRect(&self) -> Rect {
        rect(read(|a| self.node().ScrollingContentsCullRect(a)))
    }
    pub fn UserScrollableVertical(&self) -> bool {
        read(|a| self.node().UserScrollableVertical(a))
    }
    // Source: scroll_paint_property_node.h UserScrollable().
    pub fn UserScrollable(&self) -> bool {
        read(|a| self.node().UserScrollable(a))
    }
    pub fn CompositedScrollingPreferred(&self) -> bool {
        read(|a| self.node().GetCompositedScrollingPreference(a))
            == paint_property_tree::PaintCompositedScrollingPreference::Preferred
    }
    pub fn PreventViewportScrollingFromInner(&self) -> bool {
        read(|a| self.node().PreventViewportScrollingFromInner(a))
    }
    pub fn MaxScrollOffsetAffectedByPageScale(&self) -> bool {
        read(|a| self.node().MaxScrollOffsetAffectedByPageScale(a))
    }
    pub fn OverscrollBehavior(&self) -> OverscrollBehavior {
        let convert = |v| match v {
            paint_artifact::paint_property_tree::LayoutOverscrollBehavior::kNone => Type::kNone,
            paint_artifact::paint_property_tree::LayoutOverscrollBehavior::kAuto => Type::kAuto,
            paint_artifact::paint_property_tree::LayoutOverscrollBehavior::kContain => Type::kContain,
            paint_artifact::paint_property_tree::LayoutOverscrollBehavior::kChain => Type::kChain,
        };
        let b = read(|a| self.node().OverscrollBehavior(a));
        OverscrollBehavior::FromAxes(convert(b[0]), convert(b[1]))
    }
    pub fn GetSnapContainerData(&self) -> Option<SnapContainerData> {
        let (is_root, absent, snap) = read(|a| {
            let state = self.node().state(a);
            (
                state.parent.is_none(),
                state.compositor.snap_container_data_absent,
                state.compositor.snap_container_data,
            )
        });
        assert!(
            is_root || absent || snap.is_some(),
            "PaintInput rejects a non-root scroll node without native snap metadata"
        );
        snap.map(scroll_snap_type).map(SnapContainerData::FromType)
    }
    pub fn PreventScrollAxisLocking(&self) -> bool {
        read(|a| self.node().PreventScrollAxisLocking(a))
    }
    pub fn GetMainThreadRepaintReasons(&self) -> MainThreadRepaintReasons {
        let bits = read(|a| self.node().GetMainThreadRepaintReasons(a));
        let mut result = MainThreadRepaintReasons::new();
        for (i, r) in [
            MainThreadRepaintReason::kHasBackgroundAttachmentFixedObjects,
            MainThreadRepaintReason::kNotOpaqueForTextAndLCDText,
            MainThreadRepaintReason::kPreferNonCompositedScrolling,
            MainThreadRepaintReason::kBackgroundNeedsRepaintOnScroll,
        ]
        .into_iter()
        .enumerate()
        {
            if bits & (1 << i) != 0 {
                result.Put(r);
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computed_scroll_snap_type_reaches_cc_container_data() {
        let data = paint_artifact::paint_property_tree::PaintScrollSnapType {
            axis: paint_artifact::paint_property_tree::PaintScrollSnapAxis::X,
            strictness: paint_artifact::paint_property_tree::PaintScrollSnapStrictness::Mandatory,
        };
        let container = SnapContainerData::FromType(scroll_snap_type(data));
        assert_eq!(
            container.scroll_snap_type(),
            ScrollSnapType::new(false, SnapAxis::kX, SnapStrictness::kMandatory)
        );
    }
}
