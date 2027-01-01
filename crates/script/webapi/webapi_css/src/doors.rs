//! Doors: the only backward edges from the CSS area to the Page. Each is a
//! narrow callback the Page installs on the facade's `DOMBindingsHost`
//! (crates/script/webapi/webapi/src/dom_bindings/doors.rs); nothing else in this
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


/// Document::UpdateStyleAndLayoutTreeForElement, then ensure the element's
/// computed style (CSSComputedStyleDeclaration::GetPropertyCSSValue).
pub type UpdateStyleForNode = Box<dyn FnMut(dom::Node)>;

/// Document::UpdateStyleAndLayoutForNode, then one used layout metric of
/// the element (borderBoxWidth, contentHeight, ...). `None` means the metric
/// is not applicable (for example CSS width on a non-replaced inline);
/// CSSOM then serializes the computed value.
pub type ReadUsedMetric = Box<dyn FnMut(dom::Element, &str) -> Option<f64>>;

/// One completed axis of grid-template-rows or grid-template-columns.
/// The host releases its layout lease before Style serializes the values.
pub type ReadGridTracks = Box<
    dyn FnMut(dom::Element, style::queries::GridTrackSizingDirection)
        -> Option<style::queries::UsedGridTracks>,
>;

/// CSSComputedStyleDeclaration::GetPropertyCSSValue of a custom property
/// (CustomProperty::CSSValueFromComputedStyleInternal): the element's
/// computed value of `--name`, serialized; `None` when it has none. Blink
/// reads the StyleVariables on the element's ComputedStyle; here Style keeps
/// them per element, so the Page answers from `StyleEngine::Query`.
pub type ReadComputedCustomProperty = Box<dyn FnMut(dom::Element, &str) -> Option<String>>;

/// A constructed stylesheet's contents or a TreeScope's adoptedStyleSheets
/// changed without a DOM node mutation (Document::StyleEngine
/// AdoptedStyleSheetAdded/Removed, CSSStyleSheet::DidMutate): the Page
/// schedules the ordinary style lifecycle.
pub type InvalidateStyle = Box<dyn FnMut()>;

/// CSSStyleSheet::insertRule / deleteRule on a document-owned sheet: the
/// Page installs the mutated sheet in the Document's style owner.
pub type EmitStyleSheet = Box<dyn FnMut(cssom::CSSStyleSheet)>;

/// FontFaceSet status: true while at least one selected face still has
/// transport or decode work in the connected resource loader.
pub type ReadFontLoading = Box<dyn FnMut() -> bool>;

/// The source of `new FontFace(family, source)`: the
/// (CSSOMString or BinaryData) union of FontFace::Create (font_face.cc:
/// 141-162).
pub enum FontFaceSourceInit {
    /// A `src` descriptor value (`url(...)`, `local(...)`).
    CSS(String),
    /// The bytes of an ArrayBuffer / ArrayBufferView.
    Binary(Vec<u8>),
}

/// The FontFace and FontFaceSet calls that reach the Document's font
/// resources and its FontFaceCache (the font engine's rules): the Page's
/// resource fetcher creates and loads the face (CSSFontFace and its
/// RemoteFontFaceSource / BinaryDataFontFaceSource) and publishes loaded
/// connected faces to the font engine. The face objects themselves are the
/// DOM owners (`dom::font_loading`), which the area changes directly.
// Kept: FontFace's ExecutionContext -> Document resource services, impl in
// browser (frame_dom_host.rs).
pub trait FontFaceHost {
    /// FontFace::Create (font_face.cc:141-192): a new face of the
    /// Document, its descriptors given by their FontFaceDescriptors names
    /// (`style`, `weight`, ...). `None` when the Document has no resource
    /// fetcher (no committed navigation).
    fn Create(
        &self,
        family: &str,
        source: FontFaceSourceInit,
        descriptors: &[(&str, &str)],
    ) -> Option<Rc<dom::font_loading::FontFace>>;
    /// FontFace::SetPropertyFromString (font_face.cc:475-492) for the
    /// FontFaceDescriptors member `name`: SyntaxError when `value` does not
    /// parse.
    fn SetDescriptor(
        &self,
        face: &Rc<dom::font_loading::FontFace>,
        name: &str,
        value: &str,
    ) -> Result<(), dom::font_loading::FontFaceError>;
    /// FontFace::load (font_face.cc:641-647): CSSFontFace::Load when the
    /// face is unloaded, then DidBeginImperativeLoad.
    fn Load(&self, face: &Rc<dom::font_loading::FontFace>);
    /// FontFaceSet::LoadFontPromiseResolver::LoadFonts (font_face_set.cc:
    /// 181-191) over the matched faces.
    fn LoadFonts(
        &self,
        faces: Vec<Rc<dom::font_loading::FontFace>>,
        promise: Rc<dyn dom::font_loading::FontFaceArrayPromise>,
    );
    /// FontFaceCache::AddFontFace / RemoveFontFace and CSSFontSelector::
    /// FontFaceInvalidated after FontFaceSet add / delete / clear
    /// (font_face_set.cc:62-124).
    fn FontFaceSetChanged(&self);
}

use std::rc::Rc;
