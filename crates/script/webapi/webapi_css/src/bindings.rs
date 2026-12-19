//! The generated interfaces of this area (`idl`): their registration
//! entries, the receivers they dispatch on and the selection of each
//! interface's native implementation. The facade registers `INTERFACES`
//! and, for a member a registered interface declares, resolves the receiver
//! wrapper to a [`CSSReceiver`] and calls [`Dispatch`] with the declaring
//! interface the receiver implements.
//!
//! Blink's generated v8_css_*.cc callbacks unwrap the receiver to its
//! ScriptWrappable (InlineCSSStyleDeclaration, CSSComputedStyleDeclaration,
//! CSSStyleSheet, CSSRuleList, CSSRule, FontFaceSet) and call it; the
//! facade's wrapper table plays the unwrap here, and [`CSSWrappers`] is the
//! ToV8 direction for the CSSOM objects a member returns.

use std::cell::RefCell;
use std::rc::Rc;

use dom::dom_mutation::DOMMutation;
use dom::DOM;
use javascript::javascript_runtime::{HostObjectId, HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::IDLOperation;

use crate::css_style_declaration::{CSSOMDocument, CSSOMWorldSlot};
use crate::doors::{
    EmitStyleSheet, FontFaceHost, InvalidateStyle, ReadComputedCustomProperty, ReadFontLoading,
    ReadUsedMetric, UpdateStyleForNode,
};
use crate::style_sheet::StyleSheetRef;

pub use crate::idl::{BOOTSTRAP_SOURCE, INTERFACES};

/// The native object behind a CSS wrapper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSReceiver {
    /// `element.style`: the element's InlineCSSStyleDeclaration (element
    /// arena index and its wrapper id, which the DOM mutation targets).
    InlineStyle { element: usize, element_id: HostObjectId },
    /// `getComputedStyle(element, pseudoElt)`: CSSComputedStyleDeclaration
    /// of `element` with its parsed pseudo_element_specifier_.
    ComputedStyle {
        element: usize,
        pseudo: crate::computed_style::ComputedStylePseudo,
    },
    /// A CSSStyleSheet (also its StyleSheet members).
    StyleSheet(StyleSheetRef),
    /// `sheet.cssRules` / `sheet.rules`.
    RuleList(StyleSheetRef),
    /// `sheet.cssRules[index]`.
    Rule(StyleSheetRef, usize),
    /// `document.fonts` of the Document node `document`.
    FontFaceSet { document: usize },
    /// `styleSheets` of the Document or ShadowRoot node `scope`
    /// (TreeScope::StyleSheets).
    StyleSheetList { scope: usize },
    /// The CSSStyleSheet interface object itself (`new CSSStyleSheet()`):
    /// the constructor runs on the current Document node `document`.
    StyleSheetConstructor { document: usize },
    /// A FontFace, by its DOM owner's identity (the wrapper table holds the
    /// `dom::font_loading::FontFace`).
    FontFace { owner: u64 },
    /// The FontFace interface object itself (`new FontFace(...)`,
    /// [CallWith=ExecutionContext]: the Window's Document).
    FontFaceConstructor,
}

/// The facade's wrapper store for the CSSOM objects a member returns
/// (Blink ToV8 of a ScriptWrappable: one wrapper per native object in the
/// main world, so `sheet.cssRules === sheet.cssRules` for [SameObject]).
/// `&self`: the facade keeps its tables behind cells, as its collection ids.
pub trait CSSWrappers {
    fn StyleSheet(&self, sheet: StyleSheetRef) -> HostObjectRef;
    fn RuleList(&self, sheet: StyleSheetRef) -> HostObjectRef;
    fn Rule(&self, sheet: StyleSheetRef, index: usize) -> HostObjectRef;
    /// ToV8 of a FontFace: its one wrapper, which keeps the face alive.
    fn FontFace(&self, face: &Rc<dom::font_loading::FontFace>) -> HostObjectRef;
    /// V8FontFace::ToWrappable: the FontFace of wrapper `wrapper`, if it is
    /// one.
    fn FontFaceOf(&self, wrapper: u64) -> Option<Rc<dom::font_loading::FontFace>>;
    /// The wrapped FontFace of DOM owner identity `owner`
    /// (`CSSReceiver::FontFace`).
    fn FontFaceByOwner(&self, owner: u64) -> Option<Rc<dom::font_loading::FontFace>>;
    /// The FontFaceSet wrapper of the Document wrapper id `document`, once
    /// document.fonts was read.
    fn FontFaceSet(&self, document: u64) -> Option<HostObjectRef>;
}

/// The Page doors a CSS member may call (crate::doors), lent by the facade's
/// `DOMBindingsHost` for one dispatch.
#[derive(Default)]
pub struct CSSDoors<'a> {
    pub invalidate_style: Option<&'a mut InvalidateStyle>,
    pub emit_style_sheet: Option<&'a mut EmitStyleSheet>,
    pub update_style: Option<&'a mut UpdateStyleForNode>,
    pub read_metric: Option<&'a mut ReadUsedMetric>,
    pub read_custom_property: Option<&'a mut ReadComputedCustomProperty>,
    pub read_font_loading: Option<&'a mut ReadFontLoading>,
    /// The Document's font resources and FontFaceCache (FontFace /
    /// FontFaceSet).
    pub font_faces: Option<Rc<dyn FontFaceHost>>,
}

/// Everything a generated CSS member reaches for one dispatch. No document
/// borrow is held across the call: each member borrows `document_owner`
/// itself and releases it before a door runs.
pub struct CSSBindingServices<'a> {
    pub document_owner: &'a RefCell<DOM>,
    pub cssom_document: Option<&'a CSSOMDocument>,
    pub cssom_world: &'a CSSOMWorldSlot,
    pub wrappers: &'a dyn CSSWrappers,
    pub doors: RefCell<CSSDoors<'a>>,
}

/// What one dispatched member asks the facade to do.
pub enum CSSOperation {
    /// Return `result`.
    Done(HostResult),
    /// Emit `mutation` (Element::InlineStyleChanged) after the dispatch
    /// returned (no document borrow is held), then return `result`.
    Mutate {
        mutation: DOMMutation,
        result: HostResult,
    },
}

/// Whether `receiver` implements the generated interface `interface`.
pub fn Implements(interface: &str, receiver: &CSSReceiver) -> bool {
    matches!(
        (interface, receiver),
        (
            "CSSStyleDeclaration",
            CSSReceiver::InlineStyle { .. } | CSSReceiver::ComputedStyle { .. }
        ) | ("CSSStyleSheet" | "StyleSheet", CSSReceiver::StyleSheet(_))
            | ("CSSStyleSheet", CSSReceiver::StyleSheetConstructor { .. })
            | ("CSSRuleList", CSSReceiver::RuleList(_))
            | ("CSSRule" | "CSSStyleRule", CSSReceiver::Rule(..))
            | ("FontFaceSet", CSSReceiver::FontFaceSet { .. })
            | ("StyleSheetList", CSSReceiver::StyleSheetList { .. })
            | ("FontFace", CSSReceiver::FontFace { .. } | CSSReceiver::FontFaceConstructor)
    )
}

/// Dispatch `member` of the generated interface `interface` on `receiver`,
/// which implements it. `None` when the interface declares no such member
/// for `operation` (the caller continues with the inherited interface, for
/// FontFaceSet EventTarget, or its own fallback).
pub fn Dispatch(
    interface: &str,
    receiver: CSSReceiver,
    services: &CSSBindingServices<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<CSSOperation> {
    use crate::css_style_declaration::InlineStyleDeclarationBinding;
    match (interface, receiver) {
        ("CSSStyleDeclaration", CSSReceiver::InlineStyle { element, element_id }) => {
            let mut binding = InlineStyleDeclarationBinding::new(services, element, element_id);
            let result = crate::idl::DispatchCSSStyleDeclaration(
                &mut binding,
                operation,
                member,
                arguments,
            )?;
            Some(match binding.mutation.take() {
                // A member records its mutation only on success.
                Some(mutation) if result.exception.is_none() => {
                    CSSOperation::Mutate { mutation, result }
                }
                _ => CSSOperation::Done(result),
            })
        }
        ("CSSStyleDeclaration", CSSReceiver::ComputedStyle { element, pseudo }) => {
            let mut binding =
                crate::computed_style::ComputedStyleDeclarationBinding::new(
                    services, element, pseudo,
                );
            crate::idl::DispatchCSSStyleDeclaration(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("CSSStyleSheet", CSSReceiver::StyleSheetConstructor { document }) => {
            let mut binding = crate::style_sheet::CSSStyleSheetBinding {
                services,
                target: crate::style_sheet::SheetTarget::Constructor { document },
            };
            crate::idl::DispatchCSSStyleSheet(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("CSSStyleSheet", CSSReceiver::StyleSheet(sheet)) => {
            let mut binding = crate::style_sheet::CSSStyleSheetBinding {
                services,
                target: crate::style_sheet::SheetTarget::Sheet(sheet),
            };
            crate::idl::DispatchCSSStyleSheet(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("StyleSheet", CSSReceiver::StyleSheet(sheet)) => {
            let mut binding = crate::style_sheet::CSSStyleSheetBinding {
                services,
                target: crate::style_sheet::SheetTarget::Sheet(sheet),
            };
            crate::idl::DispatchStyleSheet(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("CSSRuleList", CSSReceiver::RuleList(sheet)) => {
            let mut binding = crate::style_sheet::CSSRuleListBinding { services, sheet };
            crate::idl::DispatchCSSRuleList(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("CSSRule", CSSReceiver::Rule(sheet, index)) => {
            let mut binding = crate::style_sheet::CSSRuleBinding {
                services,
                sheet,
                index,
            };
            crate::idl::DispatchCSSRule(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("CSSStyleRule", CSSReceiver::Rule(sheet, index)) => {
            let mut binding = crate::style_sheet::CSSRuleBinding {
                services,
                sheet,
                index,
            };
            crate::idl::DispatchCSSStyleRule(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("FontFaceSet", CSSReceiver::FontFaceSet { document }) => {
            let mut binding = crate::font_face_set::FontFaceSetBinding { services, document };
            crate::idl::DispatchFontFaceSet(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("StyleSheetList", CSSReceiver::StyleSheetList { scope }) => {
            let mut binding = crate::style_sheet::StyleSheetListBinding { services, scope };
            crate::idl::DispatchStyleSheetList(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("FontFace", CSSReceiver::FontFace { owner }) => {
            let mut binding = crate::font_face::FontFaceBinding {
                services,
                face: services.wrappers.FontFaceByOwner(owner),
            };
            crate::idl::DispatchFontFace(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("FontFace", CSSReceiver::FontFaceConstructor) => {
            let mut binding = crate::font_face::FontFaceBinding {
                services,
                face: None,
            };
            crate::idl::DispatchFontFace(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        _ => None,
    }
}
