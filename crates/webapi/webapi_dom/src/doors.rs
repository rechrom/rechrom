//! Doors: the only backward edges from the DOM area to the Page. Each is a
//! narrow callback the Page installs on the facade's `DOMBindingsHost`
//! (crates/webapi/webapi/src/dom_bindings/doors.rs); nothing else in this
//! package reaches Page, Style lifecycle or Layout state.
//!
//! Blink's core/dom reads geometry after
//! `Document::UpdateStyleAndLayoutForNode` (core/dom/document.cc) and then
//! walks the LayoutObject; here the Page runs that lifecycle step and
//! answers with foundation values, so the area names no `layout`.

use foundation::paint_rect::PaintRect;
use foundation::LayoutOffset;
use javascript::javascript_runtime::HostObjectId;

/// Document::UpdateStyleAndLayoutTreeForElement, then ensure the element's
/// computed style (getComputedStyle, Element.checkVisibility, ...).
pub type UpdateStyleForNode = Box<dyn FnMut(HostObjectId)>;

/// Document::UpdateStyleAndLayoutForNode, then Element::getClientRects:
/// the element's border-box rects in CSS pixels, empty without a box.
pub type ReadElementGeometry = Box<dyn FnMut(HostObjectId) -> Vec<PaintRect>>;

/// Document::UpdateStyleAndLayoutForNode, then one used layout metric of
/// the element (offsetWidth, clientHeight, scrollWidth, borderBoxWidth,
/// contentHeight, ...). `None` means the metric is not applicable (for
/// example CSS width on a non-replaced inline); CSSOM then serializes the
/// computed value.
pub type ReadUsedMetric = Box<dyn FnMut(HostObjectId, &str) -> Option<f64>>;

/// Element::setScrollLeft / setScrollTop: the Page routes the new offset
/// through the element's scrollable area.
pub type WriteElementScroll = Box<dyn FnMut(HostObjectId, LayoutOffset)>;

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
        node: HostObjectId,
    ) -> Option<std::rc::Rc<dyn intersection_observer::IntersectionObserverTarget>>;
    /// The Document's IntersectionObserver environment, creating its
    /// controller on first use.
    fn IntersectionEnvironment(
        &self,
    ) -> Option<std::rc::Rc<dyn intersection_observer::IntersectionObserverEnvironment>>;
    /// The ResizeObserver target of Element `node`.
    fn ResizeTarget(
        &self,
        node: HostObjectId,
    ) -> Option<std::rc::Rc<dyn resize_observer::ResizeObserverTarget>>;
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
