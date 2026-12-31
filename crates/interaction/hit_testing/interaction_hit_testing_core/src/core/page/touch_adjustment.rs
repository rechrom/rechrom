//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/page/touch_adjustment.h:37-70, .cc:494-608.
use crate::core::layout::hit_test_result::NodeSet;
use foundation::PhysicalSize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchAdjustmentCandidateType {
    kClickable,
    kContextMenu,
    kStylusWritable,
}

/// Live frame, DOM and layout facts borrowed during candidate selection.
// Kept: upward facet; the interaction facade lends the frame and node owners.
pub trait TouchAdjustmentContext {
    type Node: Clone;
    fn Identity(&self, node: &Self::Node) -> u128;
    fn ParentOrShadowHost(&self, node: &Self::Node) -> Option<Self::Node>;
    fn ParentShadowHostOrOwner(&self, node: &Self::Node) -> Option<Self::Node>;
    fn WillRespondToMouseClickEvents(&self, node: &Self::Node) -> bool;
    fn WillRespondToMouseMoveEvents(&self, node: &Self::Node) -> bool;
    fn IsElement(&self, node: &Self::Node) -> bool;
    fn IsIFrameElement(&self, node: &Self::Node) -> bool;
    fn IsMouseFocusable(&self, node: &Self::Node) -> bool;
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: &Self::Node) -> bool;
    fn ComputedStyleAffectedByActiveOrHover(&self, node: &Self::Node) -> bool;
    fn EffectiveTouchAction(&self, node: &Self::Node) -> foundation::TouchAction;
    fn ContextMenuFacts(&self, node: &Self::Node) -> ContextMenuNodeFacts;
    fn UpdateStyleAndLayoutTree(&self, node: &Self::Node);
    fn IsEditable(&self, node: &Self::Node) -> bool;
    fn HasLayoutObject(&self, node: &Self::Node) -> bool;
    fn AbsoluteQuads(&self, node: &Self::Node) -> Vec<gfx::QuadF>;
    fn AbsoluteQuadsForRange(
        &self,
        node: &Self::Node,
        range: std::ops::Range<u32>,
    ) -> Vec<gfx::QuadF>;
    fn ForEachWordRange(&self, node: &Self::Node, append: &mut dyn FnMut(std::ops::Range<u32>));
    fn LayoutSelectionRange(&self, node: &Self::Node) -> std::ops::Range<u32>;
    fn ConvertRectToRootFrame(&self, node: &Self::Node, rect: gfx::Rect) -> gfx::Rect;
    fn ConvertPointToRootFrame(&self, node: &Self::Node, point: gfx::Point) -> gfx::Point;
    fn IsDescendantOf(&self, node: &Self::Node, ancestor: &Self::Node) -> bool;
    fn IsPseudoElement(&self, node: &Self::Node) -> bool;
    fn HasActivationBehavior(&self, node: &Self::Node) -> bool;
}

#[derive(Default)]
pub struct ContextMenuNodeFacts {
    pub is_text: bool,
    pub is_shadow_root: bool,
    pub is_layout_box: bool,
    pub is_link: bool,
    pub is_image_media_or_svg_image: bool,
    pub can_be_selection_leaf: bool,
    pub should_select_on_contextual_menu_click: bool,
    pub is_selected: bool,
}

/// A list-based hit in paint order. The node handles keep their document
/// identity. Both the hotspot and the contact area are in root coordinates.
pub struct TouchAdjustmentQuery<'a> {
    pub context: &'a dyn TouchAdjustmentContext<Node = dom::Node>,
    pub kind: TouchAdjustmentCandidateType,
    pub hotspot: gfx::Point,
    pub touch: gfx::Rect,
    pub nodes: &'a NodeSet,
}

// Kept: injected touch area and candidate policy shared by PointerEventManager
// and EventHandler (touch_adjustment.h:37-70, touch_adjustment.cc:494-608).
pub trait ITouchAdjustmentEngine: 'static {
    fn GetHitTestRectForAdjustment(
        &self,
        touch: PhysicalSize,
        device_scale: f32,
        inspector_override: f32,
        page_scale: f32,
    ) -> PhysicalSize;
    fn FindBestTouchAdjustmentCandidate(
        &self,
        query: &TouchAdjustmentQuery<'_>,
    ) -> Option<(dom::Node, gfx::Point)>;
}
