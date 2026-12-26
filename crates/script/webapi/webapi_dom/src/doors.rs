//! Doors: the only backward edges from the DOM area to the Page. Each is a
//! narrow callback the Page installs on the facade's `DOMBindingsHost`
//! (crates/script/webapi/webapi/src/dom_bindings/doors.rs); nothing else in this
//! package reaches Page, Style lifecycle or Layout state.
//!
//! Blink's core/dom reads geometry after
//! `Document::UpdateStyleAndLayoutForNode` (core/dom/document.cc) and then
//! walks the LayoutObject; here the Page runs that lifecycle step and
//! answers with foundation values, so the area names no `layout`.

use foundation::paint_rect::PaintRect;
use foundation::LayoutOffset;

/// Document::UpdateStyleAndLayoutTreeForElement, then ensure the element's
/// computed style (getComputedStyle, Element.checkVisibility, ...).
pub type UpdateStyleForNode = Box<dyn FnMut(dom::Node)>;

/// Document::UpdateStyleAndLayoutForNode, then Element::getClientRects:
/// the element's border-box rects in CSS pixels, empty without a box.
pub type ReadElementGeometry = Box<dyn FnMut(dom::Element) -> Vec<PaintRect>>;

/// One node Range::GetBorderAndTextQuads (range.cc:1718-1805) asks Layout
/// for, in the range's tree order. The DOM walk choosing them is the area's
/// (`range::BorderAndTextQuadSources`); the quads are the Page's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeQuadSource {
    /// A wholly selected element: LayoutObject::AbsoluteQuads, adjusted by
    /// Document::AdjustQuadsForScrollAndAbsoluteZoom.
    Element(u64),
    /// A Text node's characters `[start, end)` (`end` is `u32::MAX` past a
    /// node the range ends after): ComputeTextQuads over its LayoutText,
    /// including the ::first-letter part.
    Text { node_id: u64, start: u32, end: u32 },
}

/// Range::getClientRects / BoundingRect (range.cc:1681-1695,1807-1833):
/// Document::UpdateStyleAndLayout, then each source's quads, in order, as
/// their bounding boxes (DOMRectList's DOMRect::FromRectF(quad.BoundingBox())).
pub type ReadRangeGeometry = Box<dyn FnMut(&[RangeQuadSource]) -> Vec<PaintRect>>;

/// Document::UpdateStyleAndLayoutForNode, then one used layout metric of
/// the element (offsetWidth, clientHeight, scrollWidth, borderBoxWidth,
/// contentHeight, ...). `None` means the metric is not applicable (for
/// example CSS width on a non-replaced inline); CSSOM then serializes the
/// computed value.
pub type ReadUsedMetric = Box<dyn FnMut(dom::Element, &str) -> Option<f64>>;

/// Element::ScrollLayoutBoxTo/By and the scrollLeft/scrollTop setters.
/// The target is already absolute, but the scroll source and behavior
/// must survive the handoff to ScrollableArea.
pub struct ElementScroll {
    pub offset: LayoutOffset,
    pub behavior: &'static str,
    pub relative: bool,
}
pub type WriteElementScroll = Box<dyn FnMut(dom::Element, ElementScroll)>;

/// One Element.scrollIntoView / scrollIntoViewIfNeeded request after the
/// IDL conversion (element.cc:2263-2294, 2363-2385). `Options` carries the
/// ScrollIntoViewOptions enum values ("start" / "center" / "end" /
/// "nearest" / "auto" and the ScrollBehavior "auto" / "instant" /
/// "smooth"); a boolean argument was already turned into its options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollIntoViewRequest {
    Options {
        block: &'static str,
        inline: &'static str,
        behavior: &'static str,
    },
    IfNeeded {
        center_if_needed: bool,
    },
}

/// Element::scrollIntoViewWithOptions / scrollIntoViewIfNeeded: the Page
/// runs Document::UpdateStyleAndLayoutForNode, then Layout's
/// ScrollRectToVisible over the element's LayoutObject
/// (scroll_into_view_util.cc), and routes the moved scrollers.
pub type ScrollElementIntoView = Box<dyn FnMut(dom::Element, ScrollIntoViewRequest)>;

/// TreeScope::ElementFromPoint / ElementsFromPoint's hit test
/// (tree_scope.cc:220-261, 422-436): the Page checks
/// PointInFrameContentIfVisible (`None`: the point is outside the frame's
/// visible content), then hit-tests the frame's LayoutView at the point in
/// CSS pixels with HitTestRequest::kReadOnly | kActive (plus kListBased |
/// kPenetratingList when `list_based`). The answer is the hit node ids:
/// the InnerNode (at most one), or the list-based result in its order.
/// Retargeting into the calling TreeScope is the area's
/// (TreeScope::ElementForHitTest).
pub type HitTestPoint = Box<dyn FnMut(f64, f64, bool) -> Option<Vec<u64>>>;

/// Document::caretRangeFromPoint's HitTestInDocument and
/// HitTestResult::GetPosition (document.cc, hit_test_result.cc:203-251):
/// the Page checks PointInFrameContentIfVisible, hit-tests the frame's
/// LayoutView at the point in CSS pixels (kReadOnly | kActive) and answers
/// the hit's caret position, parent anchored, as its container node id and
/// offset. `None`: no layout, a point outside the visible content, or a hit
/// without a position. Adjusting into the calling TreeScope is the area's
/// (CreateRangeAdjustedToTreeScope).
pub type CaretPositionPoint = Box<dyn FnMut(f64, f64) -> Option<(u64, usize)>>;

/// The Page's observer targets of this Window's Document (`observers`):
/// the canonical layout-backed target an Element (or the Document, as an
/// explicit root) keeps for its observations (Element::
/// EnsureIntersectionObserverData / EnsureResizeObserverData) and the
/// Document's IntersectionObserverController environment (Document::
/// EnsureIntersectionObserverController: the Page's clock, task posting and
/// post-lifecycle update). Layout is read by the targets, never copied.
pub trait ObserverTargets {
    /// The IntersectionObserver target of node `node` (an Element, or the
    /// Document for an explicit root); `None` for any other node.
    fn IntersectionTarget(
        &self,
        node: dom::Node,
    ) -> Option<std::rc::Rc<dyn intersection_observer::IntersectionObserverTarget>>;
    /// The Document's IntersectionObserver environment, creating its
    /// controller on first use.
    fn IntersectionEnvironment(
        &self,
    ) -> Option<std::rc::Rc<dyn intersection_observer::IntersectionObserverEnvironment>>;
    /// The ResizeObserver target of Element `element`.
    fn ResizeTarget(
        &self,
        element: dom::Element,
    ) -> Option<std::rc::Rc<dyn resize_observer::ResizeObserverTarget>>;
}

/// The Document's `parser_` (document.h, a ScriptableDocumentParser) as
/// Document::open / write / close reach it (document.cc:3939-4100,
/// 4296-4314, 4814-4890). The HTMLDocumentParser lives above DOM
/// (html_parser), and the parser-blocking script's insertion point belongs
/// to the script runner that drives the Loader's parser, so the area
/// reaches both through this door. The parser lifecycle state (IsParsing,
/// WasCreatedByScript, IsExecutingScript) is read from the DOM's
/// `DocumentParserLifecycle`, never through the door.
// Kept: ScriptableDocumentParser (Document::parser_), impl in script_runner
pub trait DocumentParserDoor {
    /// `parser_ && parser_->HasInsertionPoint()` (document.cc:4858).
    fn HasInsertionPoint(&self) -> bool;
    /// `parser_->insert(text)` (document.cc:4889): input at the insertion
    /// point, parsed synchronously by a script-created parser.
    fn Insert(&mut self, text: &str);
    /// Document::ImplicitOpen(kForceSynchronousParsing) after its
    /// RemoveChildren (document.cc:4079-4099: SetCompatibilityMode,
    /// DetachParser, CreateParser, SetParsingState(kParsing),
    /// SetReadyState(kLoading)), then SetWasCreatedByScript(true)
    /// (document.cc:4010-4012).
    fn ImplicitOpen(&mut self);
    /// Document::close's `parser_->Finish()` (document.cc:4306-4308):
    /// insert the explicit EOF and run the parser to its end.
    fn Finish(&mut self);
}

/// Element::setPointerCapture / releasePointerCapture / hasPointerCapture
/// (core/dom/element.cc:10091-10131): the request the generated Element
/// members hand to the Page's pointer capture door (PointerEventManager,
/// reached through the frame's EventHandler).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCaptureOperation {
    Set,
    Release,
    Has,
}

/// Document.execCommand's query members (queryCommandSupported, ...)
/// through the Page's Interaction editor (core/editing/commands/editor_command.cc).
pub type DocumentEditorCommandHandler = std::rc::Rc<
    dyn Fn(
        interaction::editor::DocumentEditorCommandOperation,
        &str,
        &str,
        &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
    ) -> Result<
        interaction::editor::DocumentEditorCommandResult,
        interaction::editor::EditorCommandError,
    >,
>;
/// WebAPI checks the optional union while Browser holds Interaction's opaque
/// prepared command transaction. The editing engine never reads script values.
pub type DocumentEditorCommandValueCheck<'a> = dyn FnMut(
        bool,
        &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
    ) -> Result<String, javascript::javascript_runtime::HostResult>
    + 'a;
/// Document.execCommand through the Page's Interaction editor.
pub type DocumentEditorCommandExecutor = std::rc::Rc<
    dyn Fn(
        &str,
        &mut DocumentEditorCommandValueCheck<'_>,
        &mut dyn javascript::javascript_runtime::JavaScriptHostRuntime,
    ) -> javascript::javascript_runtime::HostResult,
>;

/// DOMSelection is owned by Interaction's retained FrameSelection.  WebAPI
/// only projects boundary values and routes mutations; it never stores a
/// second selection or derives one from JavaScript wrapper state.
#[derive(Clone)]
pub struct DOMSelectionHost {
    /// FrameSelection::GetSelectionInDomTree.
    pub read: std::rc::Rc<dyn Fn() -> Option<interaction::editor::DOMSelectionSnapshot>>,
    /// DomSelection::PrimaryRangeOrNull's endpoints: the cached Selection API
    /// range, or the visible selection (CreateRangeFromSelectionEditor).
    pub range: std::rc::Rc<dyn Fn() -> Option<interaction::editor::DOMSelectionSnapshot>>,
    pub write: std::rc::Rc<dyn Fn(Option<dom::DOMStaticRange>) -> bool>,
    pub text: std::rc::Rc<dyn Fn() -> Vec<u16>>,
}
