//! Doors: the only backward edges from the CSS area to the Page. Each is a
//! narrow callback the Page installs on the facade's `DOMBindingsHost`
//! (crates/webapi/webapi/src/dom_bindings/services.rs); nothing else in this
//! package reaches Page, the Style lifecycle or Layout state.
//!
//! Blink's core/css reads computed and used values after
//! `Document::UpdateStyleAndLayoutTreeForElement` /
//! `UpdateStyleAndLayoutForNode` (core/dom/document.cc); here the Page runs
//! that lifecycle step and answers with foundation values, so the area names
//! no `layout`. The two lifecycle doors are the same callback types as
//! `webapi_dom::doors::{UpdateStyleForNode, ReadUsedMetric}` (one Page
//! callback serves both areas); the aliases are repeated here because areas
//! never name each other.

use javascript::javascript_runtime::HostObjectId;

/// Document::UpdateStyleAndLayoutTreeForElement, then ensure the element's
/// computed style (CSSComputedStyleDeclaration::GetPropertyCSSValue).
pub type UpdateStyleForNode = Box<dyn FnMut(HostObjectId)>;

/// Document::UpdateStyleAndLayoutForNode, then one used layout metric of
/// the element (borderBoxWidth, contentHeight, ...). `None` means the metric
/// is not applicable (for example CSS width on a non-replaced inline);
/// CSSOM then serializes the computed value.
pub type ReadUsedMetric = Box<dyn FnMut(HostObjectId, &str) -> Option<f64>>;

/// A constructed stylesheet's contents or a TreeScope's adoptedStyleSheets
/// changed without a DOM node mutation (Document::StyleEngine
/// AdoptedStyleSheetAdded/Removed, CSSStyleSheet::DidMutate): the Page
/// schedules the ordinary style lifecycle.
pub type InvalidateStyle = Box<dyn FnMut()>;

/// CSSStyleSheet::insertRule / deleteRule on a document-owned sheet: the
/// Page installs the mutated sheet in the Document's style owner.
pub type EmitStyleSheet = Box<dyn FnMut(cssom::CSSStyleSheet)>;

/// One sampled Web Animations effect (element wrapper id, effect id, time,
/// the effect's interpolated declarations): the Page applies them as the
/// element's animation style (Blink ElementAnimations / CSSAnimationUpdate).
pub type SampleAnimation = Box<dyn FnMut(HostObjectId, u64, f64, Vec<cssom::CSSDeclaration>)>;

/// FontFaceSet status: true while at least one selected face still has
/// transport or decode work in the connected resource loader.
pub type ReadFontLoading = Box<dyn FnMut() -> bool>;
