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
    ReadGridTracks, ReadUsedMetric, UpdateStyleForNode,
};
use crate::style_sheet::{RulePath, StyleSheetRef};
use style::cssom_rules::CSSOMRuleKind;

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
    /// A CSSRuleList: `sheet.cssRules` (the root path) or the `cssRules`
    /// of the rule at the path.
    RuleList(StyleSheetRef, RulePath),
    /// A CSSRule of the class `kind` (`sheet.cssRules[i]`,
    /// `rule.cssRules[j]`, ...).
    Rule {
        sheet: StyleSheetRef,
        path: RulePath,
        kind: CSSOMRuleKind,
    },
    /// The MediaList of the @media / @import rule at the path.
    MediaList(StyleSheetRef, RulePath),
    /// `rule.style`: the CSSStyleDeclaration of the rule at the path
    /// (StyleRuleCSSStyleDeclaration).
    RuleStyle(StyleSheetRef, RulePath),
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
    /// The CSSRuleList of the sheet (`parent` the root) or of the rule at
    /// `parent`.
    fn RuleList(&self, sheet: StyleSheetRef, parent: RulePath) -> HostObjectRef;
    /// The CSSRule wrapper of the rule at `path`, of the class `kind`.
    fn Rule(&self, sheet: StyleSheetRef, path: RulePath, kind: CSSOMRuleKind) -> HostObjectRef;
    /// The MediaList of the rule at `rule`.
    fn MediaList(&self, sheet: StyleSheetRef, rule: RulePath) -> HostObjectRef;
    /// A rule was inserted at (`inserted`) or deleted from `index` of the
    /// list at `parent`: the wrappers after it move with their rules, the
    /// deleted rule's wrappers leave the sheet
    /// (child_rule_cssom_wrappers_.insert / EraseAt).
    #[cfg(cssom_editing)]
    fn RulesMoved(&self, sheet: StyleSheetRef, parent: RulePath, index: usize, inserted: bool);
    /// The sheet's rules were replaced (CSSStyleSheet::SetText): every rule
    /// wrapper leaves the sheet.
    fn RulesReplaced(&self, sheet: StyleSheetRef);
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
    pub read_grid_tracks: Option<&'a mut ReadGridTracks>,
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
    if let CSSReceiver::Rule { kind, .. } = receiver {
        // The rule class's interface and its ancestors (css_rule.idl,
        // css_grouping_rule.idl, css_condition_rule.idl).
        return interface == "CSSRule"
            || interface == kind.InterfaceName()
            || (interface == "CSSGroupingRule" && kind.IsGrouping())
            || (interface == "CSSConditionRule" && kind.IsCondition());
    }
    matches!(
        (interface, receiver),
        (
            "CSSStyleDeclaration",
            CSSReceiver::InlineStyle { .. } | CSSReceiver::ComputedStyle { .. } | CSSReceiver::RuleStyle(..)
        ) | ("CSSStyleSheet" | "StyleSheet", CSSReceiver::StyleSheet(_))
            | ("CSSStyleSheet", CSSReceiver::StyleSheetConstructor { .. })
            | ("CSSRuleList", CSSReceiver::RuleList(..))
            | ("MediaList", CSSReceiver::MediaList(..))
            | ("FontFaceSet", CSSReceiver::FontFaceSet { .. })
            | ("StyleSheetList", CSSReceiver::StyleSheetList { .. })
            | ("FontFace", CSSReceiver::FontFace { .. } | CSSReceiver::FontFaceConstructor)
    )
}

/// Dispatch `member` of the CSSRule interface `interface` on the rule
/// wrapper's binding.
fn DispatchRule(
    interface: &str,
    binding: &mut crate::style_sheet::CSSRuleBinding<'_, '_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl;
    match interface {
        "CSSRule" => idl::DispatchCSSRule(binding, operation, member, arguments),
        "CSSGroupingRule" => idl::DispatchCSSGroupingRule(binding, operation, member, arguments),
        "CSSConditionRule" => idl::DispatchCSSConditionRule(binding, operation, member, arguments),
        "CSSStyleRule" => idl::DispatchCSSStyleRule(binding, operation, member, arguments),
        "CSSMediaRule" => idl::DispatchCSSMediaRule(binding, operation, member, arguments),
        #[cfg(css_container_queries)]
        "CSSContainerRule" => idl::DispatchCSSContainerRule(binding, operation, member, arguments),
        "CSSImportRule" => idl::DispatchCSSImportRule(binding, operation, member, arguments),
        "CSSKeyframesRule" => idl::DispatchCSSKeyframesRule(binding, operation, member, arguments),
        "CSSKeyframeRule" => idl::DispatchCSSKeyframeRule(binding, operation, member, arguments),
        "CSSNamespaceRule" => idl::DispatchCSSNamespaceRule(binding, operation, member, arguments),
        "CSSPageRule" => idl::DispatchCSSPageRule(binding, operation, member, arguments),
        "CSSMarginRule" => idl::DispatchCSSMarginRule(binding, operation, member, arguments),
        "CSSLayerBlockRule" => {
            idl::DispatchCSSLayerBlockRule(binding, operation, member, arguments)
        }
        "CSSLayerStatementRule" => {
            idl::DispatchCSSLayerStatementRule(binding, operation, member, arguments)
        }
        "CSSPropertyRule" => idl::DispatchCSSPropertyRule(binding, operation, member, arguments),
        "CSSScopeRule" => idl::DispatchCSSScopeRule(binding, operation, member, arguments),
        // CSSSupportsRule, CSSStartingStyleRule, CSSFontFaceRule and
        // CSSNestedDeclarations bind no native member (`style` is a host
        // member the facade prepares).
        _ => None,
    }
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
        ("CSSRuleList", CSSReceiver::RuleList(sheet, parent)) => {
            let mut binding = crate::style_sheet::CSSRuleListBinding {
                services,
                sheet,
                parent,
            };
            crate::idl::DispatchCSSRuleList(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        (interface, CSSReceiver::Rule { sheet, path, kind }) => {
            let mut binding = crate::style_sheet::CSSRuleBinding {
                services,
                sheet,
                path,
                kind,
            };
            DispatchRule(interface, &mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("MediaList", CSSReceiver::MediaList(sheet, rule)) => {
            let mut binding = crate::style_sheet::MediaListBinding {
                services,
                sheet,
                rule,
            };
            crate::idl::DispatchMediaList(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("CSSStyleDeclaration", CSSReceiver::RuleStyle(sheet, rule)) => {
            let mut binding = crate::style_sheet::RuleStyleDeclarationBinding {
                services,
                sheet,
                rule,
            };
            crate::idl::DispatchCSSStyleDeclaration(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("FontFaceSet", CSSReceiver::FontFaceSet { document })
            if dom::font_loading::FONT_LOADING_API =>
        {
            let mut binding = crate::font_face_set::FontFaceSetBinding { services, document };
            crate::idl::DispatchFontFaceSet(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("StyleSheetList", CSSReceiver::StyleSheetList { scope }) => {
            let mut binding = crate::style_sheet::StyleSheetListBinding { services, scope };
            crate::idl::DispatchStyleSheetList(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("FontFace", CSSReceiver::FontFace { owner })
            if dom::font_loading::FONT_LOADING_API =>
        {
            let mut binding = crate::font_face::FontFaceBinding {
                services,
                face: services.wrappers.FontFaceByOwner(owner),
            };
            crate::idl::DispatchFontFace(&mut binding, operation, member, arguments)
                .map(CSSOperation::Done)
        }
        ("FontFace", CSSReceiver::FontFaceConstructor)
            if dom::font_loading::FONT_LOADING_API =>
        {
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
