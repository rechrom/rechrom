//! Call-scoped PointerEventManager geometry leaves. Every query releases its
//! Layout/Paint borrows before dispatch can reenter script or layout.
use crate::hit_testing_unit::cursor::{
    PreparedLocalChildFrameQueries, ResidentDOMNodes,
};
use crate::ownership::InteractionDocument;
use foundation::{gfx, LayoutUnit, PhysicalOffset, PhysicalRect, PhysicalSize, TouchAction};
use interaction_hit_testing::{
    core::{
        layout::{
            hit_test_location::HitTestLocation,
            hit_test_request::RequestType,
            hit_test_result::{HitTestNode, HitTestResult, HitTestResultRequest},
        },
        page::touch_adjustment::{self, TouchAdjustmentCandidateType, TouchAdjustmentContext},
    },
    resident::{
        query_services::{ResidentQueryError, ResidentQueryServices, ResidentQueryViewport},
        ResidentLayer,
    },
};
use layout::result::LayoutOutput;
use layout::result::PaintFragmentCursor;

pub type PointerHitResult = HitTestResult<'static, ()>;
pub struct PointerHit {
    pub location: HitTestLocation,
    pub result: PointerHitResult,
}
#[derive(Clone, Copy, Debug)]
pub enum PointerGeometryError {
    Detached,
    NoLayout,
    Resident(ResidentQueryError),
    MissingTextSettings,
}
pub use interaction_editing::core::editing::editing_behavior::InteractionTextSettings;
/// Page lends its resident owners for one method call and releases them before
/// this value returns to dispatch. Results retain only canonical source nodes.
// Kept: embedder service (the Page's LocalFrameView hit-test geometry and
// lifecycle; implemented in browser).
pub trait PagePointerGeometry {
    fn PrepareLifecycleExceptPaint(&self) -> Result<(), PointerGeometryError>;
    /// LayoutView::HitTestNoLifecycleUpdate over the already prepared resident
    /// owners. This call must not invoke the normal lifecycle-preparing query.
    fn EventHandlerHitTestNoLifecycleUpdate(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, PointerGeometryError>;
    fn EventHandlerHitTestNode(&self, node: u64) -> Result<Option<HitTestNode>, PointerGeometryError>;
    fn EventHandlerAbsoluteToLocalPoint(
        &self,
        node: u64,
        point: &HitTestLocation,
    ) -> Result<HitTestLocation, PointerGeometryError>;
    fn InteractionTextSettings(&self) -> Option<InteractionTextSettings>;
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: u64) -> bool;
    fn HitTest(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, PointerGeometryError>;
    fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, PointerGeometryError> {
        self.HitTest(location, request_bits)
    }
    fn HitTestAdjustmentRect(
        &self,
        point: gfx::PointF,
        size: PhysicalSize,
    ) -> Result<PointerHit, PointerGeometryError>;
    fn BestTouchAdjustment(
        &self,
        kind: TouchAdjustmentCandidateType,
        hit: &PointerHit,
        facts: &FramePointerFrame<'_, '_>,
    ) -> Result<Option<(u64, gfx::Point)>, PointerGeometryError>;
    fn EffectiveTouchAction(&self, node: u64, stylus: bool) -> TouchAction;
    fn DeviceScaleFactor(&self) -> f32;
    fn PageScaleFactor(&self) -> f32;
    fn GetHitTestRectForAdjustment(&self, width: f32, height: f32) -> PhysicalSize;
}
// The frame whose Node virtuals touch adjustment's candidate filters read
// (touch_adjustment.cc NodeRespondsToTapGesture / node_util).
pub use crate::core::input::pointer_event_manager_frame::FramePointerFrame;
pub struct PreparedPointerHitTest<'a> {
    pub document: &'a InteractionDocument,
    pub layout: LayoutOutput<'a>,
    pub fragments: PaintFragmentCursor<'a>,
    pub paint: paint::queries::PaintQuery<'a>,
    pub paths: &'a dyn paint_shape::path_hit_test::PaintPathHitTestFactory,
    pub child_frames: &'a dyn PreparedLocalChildFrameQueries,
    pub viewport: &'a dyn ResidentQueryViewport,
    pub text_settings: Option<&'a InteractionTextSettings>,
    pub native_paths: std::sync::Arc<dyn foundation::native_path::NativePathFactory>,
    pub editing_positions:
        std::rc::Rc<dyn interaction_editing::core::editing::editing_position_context::resident_editing_positions::ResidentEditingPositionQueries>,
}
impl PreparedPointerHitTest<'_> {
    /// Source EventHandler capture and link projection reuse the same resident
    /// DOM resolver as ordinary hit testing, including native node ownership.
    pub fn EventHandlerHitTestNode(&self, id: u64) -> Option<HitTestNode> {
        let nodes = ResidentDOMNodes::new(
            self.document.clone(),
            self.child_frames,
            self.editing_positions.clone(),
            self.native_paths.clone(),
        );
        let node = nodes.NodeForId(id)?;
        Some(HitTestNode::ForNode(nodes.Context(), node, None))
    }
    /// event_handler.cc:2654-2657: a target without a LayoutObject keeps the
    /// document point. This is the source fallback, not failed geometry.
    pub fn EventHandlerAbsoluteToLocalPoint(
        &self,
        id: u64,
        point: &HitTestLocation,
    ) -> HitTestLocation {
        HitTestLocation::FromPhysicalOffset(self.layout.Node(id).map_or(*point.Point(), |node| {
            node.AbsoluteToLocalPoint(point.Point())
        }))
    }
    /// The point is already in root-frame LayoutUnit coordinates, as produced
    /// by TransformWebPointerEvent. No CSS/physical conversion is repeated.
    pub fn HitTest(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, ResidentQueryError> {
        self.HitTestWithFramePolicy(location, request_bits, true)
    }
    /// LayoutView point queries stay in their originating frame. EventHandler
    /// pointer routing separately enables kAllowChildFrameContent above.
    pub fn HitTestInLocalFrame(
        &self,
        location: HitTestLocation,
        request_bits: u32,
    ) -> Result<PointerHit, ResidentQueryError> {
        self.HitTestWithFramePolicy(location, request_bits, false)
    }
    fn HitTestWithFramePolicy(
        &self,
        location: HitTestLocation,
        request_bits: u32,
        allow_child_frame_content: bool,
    ) -> Result<PointerHit, ResidentQueryError> {
        let order = self
            .paint
            .ResidentLayerOrder(
                self.fragments,
                paint::queries::ResidentLayerSelection {
                    negative_z: true,
                    normal_flow: true,
                    positive_z: true,
                },
                true,
            )
            .ok_or(ResidentQueryError::MissingLayerOrder)?;
        drop(order);
        let nodes = ResidentDOMNodes::new(
            self.document.clone(),
            self.child_frames,
            self.editing_positions.clone(),
            self.native_paths.clone(),
        );
        let services = ResidentQueryServices::new(
            self.paint,
            self.fragments,
            &nodes,
            self.viewport,
            self.paths,
        );
        let layer = ResidentLayer::new(self.paint, self.fragments, self.fragments, &services)
            .ok_or(ResidentQueryError::MissingRootPaintLayer)?;
        // EventHandler::HitTestResultAtLocation cc:444-447.
        let request = HitTestResultRequest::<()>::new(
            request_bits
                | if allow_child_frame_content {
                    RequestType::kAllowChildFrameContent as u32
                } else {
                    0
                },
            None,
        );
        let mut result = PointerHitResult::new(&request, &location);
        let area = PhysicalRect::new(PhysicalOffset::default(), self.fragments.Cursor().Size());
        interaction_hit_testing::core::paint::paint_layer_hit_test::HitTest(
            &layer,
            &location,
            &mut result,
            &area,
        );
        if let Some(error) = services.QueryError() {
            return Err(error);
        }
        Ok(PointerHit { location, result })
    }
    // Source pointer_event_manager.cc:516-522.
    pub fn HitTestAdjustmentRect(
        &self,
        point: gfx::PointF,
        size: PhysicalSize,
    ) -> Result<PointerHit, ResidentQueryError> {
        let point = PhysicalOffset::new(
            LayoutUnit::FromDoubleRound(point.x() as f64),
            LayoutUnit::FromDoubleRound(point.y() as f64),
        );
        let rect = PhysicalRect::new(
            PhysicalOffset::new(point.left - size.width / 2, point.top - size.height / 2),
            size,
        );
        self.HitTestInLocalFrame(
            HitTestLocation::FromPhysicalRect(rect),
            RequestType::kTouchEvent as u32
                | RequestType::kReadOnly as u32
                | RequestType::kActive as u32
                | RequestType::kListBased as u32,
        )
    }
    pub fn BestTouchAdjustment(
        &self,
        kind: TouchAdjustmentCandidateType,
        hit: &PointerHit,
        facts: &FramePointerFrame<'_, '_>,
    ) -> Result<Option<(u64, gfx::Point)>, PointerGeometryError> {
        // EventHandler::BestNodeForHitTestResult, cc:1826-1867. Overflow
        // controls keep their original touch point so they remain draggable.
        assert!(hit.location.IsRectBasedTest());
        if kind != TouchAdjustmentCandidateType::kContextMenu
            && (hit.result.GetScrollbar().is_some() || hit.result.IsOverResizer())
        {
            return Ok(None);
        }
        if hit.location.ToEnclosingRect().IsEmpty() {
            return Ok(None);
        }
        if kind == TouchAdjustmentCandidateType::kContextMenu && self.text_settings.is_none() {
            return Err(PointerGeometryError::MissingTextSettings);
        }
        let nodes = ResidentDOMNodes::new(
            self.document.clone(),
            self.child_frames,
            self.editing_positions.clone(),
            self.native_paths.clone(),
        );
        let context = AdjustmentContext {
            query: self,
            nodes: &nodes,
            facts,
        };
        let candidates: Vec<_> = hit.result.ListBasedTestResult().iter().cloned().collect();
        let Some((node, point)) = touch_adjustment::FindBestTouchAdjustmentCandidate(
            &context,
            kind,
            self.viewport
                .LocalFramePointToRootFrame(hit.location.RoundedPoint()),
            self.viewport
                .LocalFrameRectToRootFrame(hit.location.ToEnclosingRect()),
            &candidates,
        ) else {
            return Ok(None);
        };
        Ok(Some(node.Id()).map(|id| (id, point)))
    }
    // Source touch_action_util.cc:14-59.
    pub fn EffectiveTouchAction(&self, node: u64, stylus: bool) -> TouchAction {
        let Some(node) = self.layout.Node(node) else {
            return TouchAction::kAuto;
        };
        let (mut action, _, _) = node.PointerTouchActionFacts();
        if action & TouchAction::kPanX != TouchAction::kNone
            && node.PointerHasHorizontallyScrollableAncestor()
        {
            action |= TouchAction::kInternalPanXScrolls;
        }
        if action & TouchAction::kPan != TouchAction::kNone
            && (!stylus || action & TouchAction::kPan != TouchAction::kPan)
        {
            action |= TouchAction::kInternalNotWritable;
        }
        action
    }
}
struct AdjustmentContext<'a, 'b, 'd, 's> {
    query: &'a PreparedPointerHitTest<'b>,
    nodes: &'a ResidentDOMNodes<'b>,
    facts: &'a FramePointerFrame<'d, 's>,
}
impl AdjustmentContext<'_, '_, '_, '_> {
    fn Read<T>(&self, node: &dom::Node, read: impl FnOnce(&dom::Document, usize) -> T) -> Option<T> {
        let owner = self.query.document.borrow();
        let document = owner.GetDocument();
        Some(read(document, document.FindNodeById(node.Id())?))
    }
    fn Parent(&self, node: &dom::Node) -> Option<dom::Node> {
        let id = self.Read(node, |d, i| {
            d.Node(i)
                .Parent()
                .or_else(|| d.ShadowHost(i))
                .map(|i| d.Node(i).Id())
        })??;
        self.nodes.NodeForId(id)
    }
    fn Layout<'a>(
        &'a self,
        node: &dom::Node,
    ) -> Option<layout::result::LayoutNode<'a>> {
        self.query.layout.Node(node.Id())
    }
}
impl TouchAdjustmentContext for AdjustmentContext<'_, '_, '_, '_> {
    type Node = dom::Node;
    fn Identity(&self, node: &dom::Node) -> u128 {
        node.Identity()
    }
    fn ParentOrShadowHost(&self, node: &dom::Node) -> Option<dom::Node> {
        self.Parent(node)
    }
    fn ParentShadowHostOrOwner(&self, node: &dom::Node) -> Option<dom::Node> {
        self.Parent(node)
    }
    fn WillRespondToMouseClickEvents(&self, node: &dom::Node) -> bool {
        Some(node.Id())
            .is_some_and(|id| self.facts.WillRespondToMouseClickEvents(id))
    }
    fn WillRespondToMouseMoveEvents(&self, node: &dom::Node) -> bool {
        Some(node.Id())
            .is_some_and(|id| self.facts.WillRespondToMouseMoveEvents(id))
    }
    fn IsElement(&self, node: &dom::Node) -> bool {
        self.Read(node, |d, i| d.Node(i).Type() == dom::DOMNodeType::kElement)
            .unwrap_or(false)
    }
    fn IsIFrameElement(&self, node: &dom::Node) -> bool {
        self.Read(node, |d, i| d.Node(i).IsHTMLElement("iframe"))
            .unwrap_or(false)
    }
    fn IsMouseFocusable(&self, node: &dom::Node) -> bool {
        Some(node.Id())
            .is_some_and(|id| self.facts.IsMouseFocusable(id))
    }
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: &dom::Node) -> bool {
        Some(node.Id())
            .is_some_and(|id| self.facts.ChildrenOrSiblingsAffectedByActiveOrHover(id))
    }
    fn ComputedStyleAffectedByActiveOrHover(&self, node: &dom::Node) -> bool {
        self.Layout(node).is_some_and(|n| {
            let (_, active, hover) = n.PointerTouchActionFacts();
            active || hover
        })
    }
    fn EffectiveTouchAction(&self, node: &dom::Node) -> TouchAction {
        self.Layout(node)
            .map_or(TouchAction::kAuto, |n| n.PointerTouchActionFacts().0)
    }
    fn ContextMenuFacts(&self, node: &dom::Node) -> touch_adjustment::ContextMenuNodeFacts {
        // touch_adjustment.cc:126-168,214-259. Native LayoutSelection retains
        // the source selected text range, including first-letter fragments.
        let (is_text, is_shadow_root, is_link) = self
            .Read(node, |document, index| {
                (
                    document.Node(index).Type() == dom::DOMNodeType::kText,
                    document.ShadowHost(index).is_some(),
                    document.IsLinkForEditing(index),
                )
            })
            .unwrap_or((false, false, false));
        let layout = self.Layout(node);
        let facts = layout.as_ref().map(|node| node.HitTestFacts());
        let selected = layout.as_ref().is_some_and(|node| node.IsSelected());
        touch_adjustment::ContextMenuNodeFacts {
            is_text,
            is_shadow_root,
            is_layout_box: facts.as_ref().is_some_and(|facts| facts.box_),
            is_link,
            is_image_media_or_svg_image: facts
                .as_ref()
                .is_some_and(|facts| facts.image || facts.media || facts.svg_image),
            can_be_selection_leaf: layout
                .as_ref()
                .is_some_and(|node| node.CanBeSelectionLeaf()),
            should_select_on_contextual_menu_click: self
                .query
                .text_settings
                .expect("context-menu settings admitted before source query")
                .editing_behavior
                .ShouldSelectOnContextualMenuClick(),
            is_selected: selected,
        }
    }
    fn LayoutSelectionRange(&self, node: &dom::Node) -> std::ops::Range<u32> {
        self.Layout(node)
            .expect("source selected Text retains its LayoutText")
            .LayoutSelectionRange()
    }
    fn UpdateStyleAndLayoutTree(&self, _: &dom::Node) {} // Query admission already completed this synchronous barrier.
    fn IsEditable(&self, node: &dom::Node) -> bool {
        self.nodes.Context().IsEditable(*node)
    }
    fn HasLayoutObject(&self, node: &dom::Node) -> bool {
        self.Layout(node).is_some()
    }
    fn AbsoluteQuads(&self, node: &dom::Node) -> Vec<gfx::QuadF> {
        self.Layout(node)
            .map_or_else(Vec::new, |n| n.AbsoluteQuads())
    }
    fn ForEachWordRange(&self, node: &dom::Node, append: &mut dyn FnMut(std::ops::Range<u32>)) {
        let owner = self.query.document.borrow();
        let document = owner.GetDocument();
        let Some(index) = Some(node.Id()).and_then(|id| document.FindNodeById(id)) else {
            return;
        };
        let settings = self
            .query
            .text_settings
            .expect("context-menu settings admitted before source query");
        let text = document.CharacterDataUTF16(index);
        let _ = text_break::word_break_iterator::WordBreakIterator(
            text.as_ref(),
            settings.ui_locale.as_c_str(),
            |iterator| {
                let mut last = iterator.First();
                if last == text_break::word_break_iterator::kTextBreakDone {
                    return;
                }
                loop {
                    let next = iterator.Next();
                    if next == text_break::word_break_iterator::kTextBreakDone {
                        break;
                    }
                    if iterator.IsWordTextBreak() {
                        append(last as u32..next as u32);
                    }
                    last = next;
                }
            },
        );
    }
    fn AbsoluteQuadsForRange(
        &self,
        node: &dom::Node,
        range: std::ops::Range<u32>,
    ) -> Vec<gfx::QuadF> {
        self.Layout(node)
            .map_or_else(Vec::new, |node| node.AbsoluteQuadsForRange(range))
    }
    fn ConvertRectToRootFrame(&self, _: &dom::Node, rect: gfx::Rect) -> gfx::Rect {
        self.query.viewport.LocalFrameRectToRootFrame(rect)
    }
    fn ConvertPointToRootFrame(&self, _: &dom::Node, point: gfx::Point) -> gfx::Point {
        self.query.viewport.LocalFramePointToRootFrame(point)
    }
    fn IsDescendantOf(&self, node: &dom::Node, ancestor: &dom::Node) -> bool {
        self.Read(node, |document, index| {
            let Some(ancestor) = ancestor.Index(document) else {
                return false;
            };
            let mut parent = document.Node(index).Parent();
            while let Some(node) = parent {
                if node == ancestor {
                    return true;
                }
                parent = document.Node(node).Parent();
            }
            false
        })
        .unwrap_or(false)
    }
    fn IsPseudoElement(&self, node: &dom::Node) -> bool {
        self.nodes.Context().Pseudo(*node).is_some()
    }
    fn HasActivationBehavior(&self, node: &dom::Node) -> bool {
        self.Read(node, |d, i| {
            d.PseudoElementFacts(i)
                .is_some_and(|facts| facts.HasActivationBehavior())
        })
        .unwrap_or(false)
    }
}

/// The frame's resident geometry as the SelectionController's frame view
/// outside an input (FrameSelection::Contains over its hit test and
/// Settings, with no LocalFrameView coordinate conversion).
pub struct PointerGeometrySelectionView(pub std::rc::Rc<dyn PagePointerGeometry>);
impl interaction_editing::core::editing::frame_selection_positions::SelectionFrameView
    for PointerGeometrySelectionView
{
    fn TextSettings(&self) -> Option<InteractionTextSettings> {
        self.0.InteractionTextSettings()
    }
    fn HasView(&self) -> bool {
        false
    }
    fn ConvertFromRootFrame(&self, _: (f64, f64)) -> Option<(f64, f64)> {
        None
    }
    fn HitTest(&self, location: HitTestLocation, request: u32) -> Result<PointerHitResult, String> {
        self.0
            .HitTest(location, request)
            .map(|hit| hit.result)
            .map_err(|error| format!("{error:?}"))
    }
}
