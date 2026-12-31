//! EventHandler::BestNodeForHitTestResult and the frame-local reads of
//! touch_adjustment.cc. A list hit may contain nodes from several Documents.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/input/event_handler.cc:1826-1867, core/page/touch_adjustment.cc:100-361.
use crate::{
    core::{
        layout::hit_test_location::HitTestLocation,
        page::touch_adjustment::{self, TouchAdjustmentCandidateType, TouchAdjustmentContext},
    },
    frame::FrameView,
    prepared::{PointerGeometryError, PointerHitResult, WithPreparedHitTest},
    HitTestEngines,
};
use foundation::TouchAction;
use interaction_output::core::editing::editing_behavior::InteractionTextSettings;

// Kept: EventHandler supplies the live listener and focus facts of each
// candidate's frame (touch_adjustment.cc:100-124, node.cc WillRespondToMouse*).
pub trait ITouchAdjustmentClient {
    fn WillRespondToMouseClickEvents(&self, node: &dom::Node) -> bool;
    fn WillRespondToMouseMoveEvents(&self, node: &dom::Node) -> bool;
    fn IsMouseFocusable(&self, node: &dom::Node) -> bool;
}

pub fn BestTouchAdjustment(
    view: &FrameView<'_>,
    engines: &HitTestEngines,
    text_settings: Option<&InteractionTextSettings>,
    kind: TouchAdjustmentCandidateType,
    location: &HitTestLocation,
    result: &PointerHitResult,
    facts: &dyn ITouchAdjustmentClient,
) -> Result<Option<(dom::Node, gfx::Point)>, PointerGeometryError> {
    // EventHandler::BestNodeForHitTestResult, cc:1826-1867. Overflow
    // controls keep their original touch point so they remain draggable.
    assert!(location.IsRectBasedTest());
    if kind != TouchAdjustmentCandidateType::kContextMenu
        && (result.GetScrollbar().is_some() || result.IsOverResizer())
    {
        return Ok(None);
    }
    if location.ToEnclosingRect().IsEmpty() {
        return Ok(None);
    }
    if kind == TouchAdjustmentCandidateType::kContextMenu && text_settings.is_none() {
        return Err(PointerGeometryError::MissingTextSettings);
    }
    let context = AdjustmentContext {
        view,
        text_settings,
        facts,
    };
    WithPreparedHitTest(view, Some(engines), |query| {
        query.BestTouchAdjustment(&context, kind, location, result)
    })
}

struct AdjustmentContext<'a> {
    view: &'a FrameView<'a>,
    text_settings: Option<&'a InteractionTextSettings>,
    facts: &'a dyn ITouchAdjustmentClient,
}

impl AdjustmentContext<'_> {
    fn WithOwner<T>(
        &self,
        node: &dom::Node,
        read: impl FnOnce(&FrameView<'_>, usize) -> T,
    ) -> Option<T> {
        self.view.ReadNodeOwner(node, read).ok().flatten()
    }

    fn Read<T>(
        &self,
        node: &dom::Node,
        read: impl FnOnce(&dom::Document, usize) -> T,
    ) -> Option<T> {
        self.WithOwner(node, |view, index| read(view.dom.GetDocument(), index))
    }

    fn Layout<T>(
        &self,
        node: &dom::Node,
        read: impl FnOnce(layout::result::LayoutNode<'_>) -> T,
    ) -> Option<T> {
        self.WithOwner(node, |view, _| {
            view.LayoutOutput()?.Node(node.Id()).map(read)
        })
        .flatten()
    }

    fn Parent(&self, node: &dom::Node, include_owner: bool) -> Option<dom::Node> {
        self.WithOwner(node, |view, index| {
            let doc = view.dom.GetDocument();
            if let Some(parent) = doc.Node(index).Parent().or_else(|| doc.ShadowHost(index)) {
                return Some(doc.NodeHandle(parent));
            }
            if include_owner && index == doc.Root() {
                return view.tree.OwnerElement(view.frame);
            }
            None
        })
        .flatten()
    }
}

impl TouchAdjustmentContext for AdjustmentContext<'_> {
    type Node = dom::Node;
    fn Identity(&self, node: &dom::Node) -> u128 {
        node.Identity()
    }
    fn ParentOrShadowHost(&self, node: &dom::Node) -> Option<dom::Node> {
        self.Parent(node, false)
    }
    fn ParentShadowHostOrOwner(&self, node: &dom::Node) -> Option<dom::Node> {
        self.Parent(node, true)
    }
    fn WillRespondToMouseClickEvents(&self, node: &dom::Node) -> bool {
        self.facts.WillRespondToMouseClickEvents(node)
    }
    fn WillRespondToMouseMoveEvents(&self, node: &dom::Node) -> bool {
        self.facts.WillRespondToMouseMoveEvents(node)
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
        self.facts.IsMouseFocusable(node)
    }
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, node: &dom::Node) -> bool {
        self.WithOwner(node, |view, _| {
            view.ChildrenOrSiblingsAffectedByActiveOrHover(node.Id())
        })
        .unwrap_or(false)
    }
    fn ComputedStyleAffectedByActiveOrHover(&self, node: &dom::Node) -> bool {
        self.Layout(node, |n| {
            let (_, active, hover) = n.PointerTouchActionFacts();
            active || hover
        })
        .unwrap_or(false)
    }
    fn EffectiveTouchAction(&self, node: &dom::Node) -> TouchAction {
        self.Layout(node, |n| n.PointerTouchActionFacts().0)
            .unwrap_or(TouchAction::kAuto)
    }
    fn ContextMenuFacts(&self, node: &dom::Node) -> touch_adjustment::ContextMenuNodeFacts {
        // touch_adjustment.cc:126-168,214-259. Native LayoutSelection retains
        // the source selected text range, including first-letter fragments.
        self.WithOwner(node, |view, index| {
            let document = view.dom.GetDocument();
            let layout = view
                .LayoutOutput()
                .and_then(|output| output.Node(node.Id()));
            let facts = layout.as_ref().map(|n| n.HitTestFacts());
            touch_adjustment::ContextMenuNodeFacts {
                is_text: document.Node(index).Type() == dom::DOMNodeType::kText,
                is_shadow_root: document.ShadowHost(index).is_some(),
                is_link: document.IsLinkForEditing(index),
                is_layout_box: facts.as_ref().is_some_and(|f| f.box_),
                is_image_media_or_svg_image: facts
                    .as_ref()
                    .is_some_and(|f| f.image || f.media || f.svg_image),
                can_be_selection_leaf: layout.as_ref().is_some_and(|n| n.CanBeSelectionLeaf()),
                should_select_on_contextual_menu_click: self
                    .text_settings
                    .is_some_and(|s| s.editing_behavior.ShouldSelectOnContextualMenuClick()),
                is_selected: layout.as_ref().is_some_and(|n| n.IsSelected()),
            }
        })
        .unwrap_or_default()
    }
    fn LayoutSelectionRange(&self, node: &dom::Node) -> std::ops::Range<u32> {
        self.Layout(node, |n| n.LayoutSelectionRange())
            .unwrap_or_default()
    }
    fn UpdateStyleAndLayoutTree(&self, _: &dom::Node) {} // Query admission already completed this synchronous barrier.
    fn IsEditable(&self, node: &dom::Node) -> bool {
        self.Read(node, |d, i| d.IsEditableForEditing(i))
            .unwrap_or(false)
    }
    fn HasLayoutObject(&self, node: &dom::Node) -> bool {
        self.Layout(node, |_| ()).is_some()
    }
    fn AbsoluteQuads(&self, node: &dom::Node) -> Vec<gfx::QuadF> {
        self.Layout(node, |n| n.AbsoluteQuads()).unwrap_or_default()
    }
    fn ForEachWordRange(&self, node: &dom::Node, append: &mut dyn FnMut(std::ops::Range<u32>)) {
        let Some(settings) = self.text_settings else {
            return;
        };
        self.Read(node, |document, index| {
            let text = document.CharacterDataUTF16(index);
            let _ = text_break::word_break_iterator::WordBreakIterator(
                text.as_ref(),
                &settings.ui_locale,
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
        });
    }
    fn AbsoluteQuadsForRange(
        &self,
        node: &dom::Node,
        range: std::ops::Range<u32>,
    ) -> Vec<gfx::QuadF> {
        self.Layout(node, |n| n.AbsoluteQuadsForRange(range))
            .unwrap_or_default()
    }
    fn ConvertRectToRootFrame(&self, node: &dom::Node, rect: gfx::Rect) -> gfx::Rect {
        self.WithOwner(node, |view, _| view.ConvertToRootFrameIntRect(rect))
            .unwrap_or(rect)
    }
    fn ConvertPointToRootFrame(&self, node: &dom::Node, point: gfx::Point) -> gfx::Point {
        self.WithOwner(node, |view, _| view.ConvertToRootFramePoint(point))
            .unwrap_or(point)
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
        self.Read(node, |d, i| d.PseudoElementFacts(i).is_some())
            .unwrap_or(false)
    }
    fn HasActivationBehavior(&self, node: &dom::Node) -> bool {
        self.Read(node, |d, i| {
            d.PseudoElementFacts(i)
                .is_some_and(|facts| facts.HasActivationBehavior())
        })
        .unwrap_or(false)
    }
}
