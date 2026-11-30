//! Doors: the only backward edges from the DOM area to the Page. Each is a
//! narrow callback the Page installs on the facade's `DOMBindingsHost`
//! (crates/webapi/webapi/src/dom_bindings/services.rs); nothing else in this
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
