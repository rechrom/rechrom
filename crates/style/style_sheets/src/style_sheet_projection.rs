// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CSSOM storage projection of the parser's typed stylesheet. Rechrom glue:
//! fills the cssom crate's retained rule storage (Blink wraps StyleRule in CSSRule).
//!
//! This module never parses a stylesheet or declaration list. Observer-owned
//! selector/declaration source stays authoritative; CSSOM's declaration vector
//! is a view of accepted, serialized properties, including expanded longhands.
//! Font-face and keyframes records use the same observer ranges and typed
//! property stores; no projection rediscovers syntax from the author source.
#![allow(non_snake_case)]

use foundation::url_provider::IURLProvider;
use style_parser::css_parser_context::CSSURLBase;
use style_parser::css_property_value_set::RulePropertySetRef;
use style_parser::css_value::ValueRef;
use crate::css_property_value_set::PropertySetRef;
use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use crate::{
    css_property_value_set::{CSSPropertyValueSet, CSSPropertyValueSetRuleHandle},
    parsed_style_sheet::{
        Backend, StyleRuleImport, LayerSegment, ParsedFontFaceRule, ParsedKeyframeRule,
        ParsedKeyframesRule, ParsedNestedDeclarationsRule, ParsedProjectionRule,
        ParsedStyleRule, ParsedStyleSheet,
    },
    style_rule::{LayerNameAsString, StyleRuleBase, StyleRuleBaseRef},
};
use memory_allocator::AllocatedString;
use cssom::{
    CSSDeclaration, CSSFontFaceRule, CSSKeyframeRule, CSSKeyframesRule, CSSStyleRule, CSSStyleSheet,
};
use std::rc::Rc;

/// A loader-facing effect for one translated `@import` rule. The handle keeps
/// the parser's original rule allocation; attaching a child stylesheet fills
/// that rule's source-owned child pointer rather than flattening or reparsing
/// either sheet at the browser boundary.
#[derive(Clone)]
pub struct CSSStyleSheetImportRequest {
    href: String,
    rule: Rc<StyleRuleImport>,
}
impl CSSStyleSheetImportRequest {
    pub fn Href(&self) -> &str {
        &self.href
    }

    pub fn Attach(&self, imported: &CSSStyleSheet) -> bool {
        let Some(parsed) = imported.ParsedBacking::<ParsedStyleSheet>() else {
            return false;
        };
        self.rule.AttachImportedContents(parsed.contents.clone());
        self.rule.SetImportedFontFaces(imported.font_faces.clone());
        true
    }

    /// The @font-face rules this import contributes once attached, in the
    /// order RuleSet::AddRulesFromSheet (rule_set.cc) visits them: the child
    /// sheet's own supported imports first, then the child sheet's rules.
    /// ScopedStyleResolver::AddFontFaceRules registers RuleSet::FontFaceRules,
    /// so an imported sheet's faces reach the document's FontFaceCache like
    /// the importing sheet's own, ahead of them. The import's media query is
    /// not evaluated here.
    pub fn ImportedFontFaces(&self) -> Vec<CSSFontFaceRule> {
        fn Collect(rule: &crate::style_rule_import::StyleRuleImport, out: &mut Vec<CSSFontFaceRule>) {
            if !rule.IsSupported() {
                return;
            }
            if let Some(child) = rule.GetStyleSheet() {
                for nested in child.ImportRules().clone() {
                    if let StyleRuleBase::Import(nested) = nested.as_ref() {
                        Collect(nested, out);
                    }
                }
            }
            out.extend(rule.ImportedFontFaces());
        }
        let mut out = Vec::new();
        if CSS_REGISTRY.Contains(CSSModule::Fonts) {
            Collect(&self.rule, &mut out);
        }
        out
    }
}

pub fn CSSStyleSheetImportRequests(sheet: &CSSStyleSheet) -> Vec<CSSStyleSheetImportRequest> {
    let Some(owner) = sheet.ParsedBacking::<ParsedStyleSheet>() else {
        return Vec::new();
    };
    owner
        .import_loads
        .iter()
        .map(|load| CSSStyleSheetImportRequest {
            href: load.rule.Href().Utf8(),
            rule: load.rule.clone(),
        })
        .collect()
}

/// Parse author CSS through the translated Blink parser and project the
/// resulting typed rule ownership into the DOM's retained stylesheet storage.
/// UTF-8 decoding happens exactly once at this public boundary.
pub fn ParseCSS(provider: Rc<dyn IURLProvider>, text: &str) -> CSSStyleSheet {
    ParseCSSIn(provider, text, &Default::default())
}

pub fn ParseCSSIn(
    provider: Rc<dyn IURLProvider>,
    text: &str,
    allocators: &cssom::StyleSheetAllocators,
) -> CSSStyleSheet {
    ParseCSSWithMode(
        text,
        crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        CSSURLBase::new(crate::parsed_style_sheet::SourceURL::Null, provider),
        allocators,
    )
}

/// Parse an author sheet with its response/document URL installed on the
/// production CSSParserContext. Typed URL values resolve while their token is
/// consumed and retain their author spelling separately; the source itself is
/// never rewritten.
pub fn ParseCSSWithBase(provider: Rc<dyn IURLProvider>, text: &str, base_url: &str) -> CSSStyleSheet {
    ParseCSSWithBaseIn(provider, text, base_url, &Default::default())
}

pub fn ParseCSSWithBaseIn(
    provider: Rc<dyn IURLProvider>,
    text: &str,
    base_url: &str,
    allocators: &cssom::StyleSheetAllocators,
) -> CSSStyleSheet {
    ParseCSSWithMode(
        text,
        crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        CSSURLBase::new(
            crate::parsed_style_sheet::SourceURL::Value(foundation::String::FromUtf8In(
                base_url.as_bytes(), &allocators.strings,
            )),
            provider,
        ),
        allocators,
    )
}

/// CSSOM rule mutation failures surfaced by the Web API adapter.
///
/// Chromium mutates `StyleSheetContents` through
/// `CSSStyleSheet::insertRule/deleteRule`, so the RuleSet owner and the CSSOM
/// wrapper advance together.  The retained production sheet is immutable;
/// rebuild that same owner from its exact observer source instead of editing
/// the projected `CSSStyleSheet::rules` vector and leaving a stale RuleSet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSStyleSheetRuleMutationError {
    NotSupported,
    IndexSize,
    Syntax,
    MissingTypedBacking,
}

pub(crate) fn ParseCSSLikeOwner(text: &str, owner: &ParsedStyleSheet) -> CSSStyleSheet {
    let context = owner.contents.ParserContext();
    ParseCSSWithMode(text, context.Mode(), context.URLBase().clone(), &owner.allocators)
}

fn PreserveStyleSheetOwnerMetadata(source: &CSSStyleSheet, target: &mut CSSStyleSheet) {
    target.owner_node_id = source.owner_node_id;
    target.disabled = source.disabled;
    target.alternate = source.alternate;
    target.title.clone_from(&source.title);
    target
        .owner_media_conditions
        .clone_from(&source.owner_media_conditions);
    if let Some(role) = source.UserAgentStyleSheetRole() {
        target.SetUserAgentStyleSheetRole(role);
    }

    // SetLinkMetadata projects the owner's outer media query onto every CSSOM
    // rule. Reapply that view without changing the reparsed typed owner; the
    // resolver consumes owner media at the sheet boundary.
    for media in source.owner_media_conditions.iter().rev() {
        let outer = media.clone();
        target.TransformRuleProjection(move |rules| {
            for rule in rules {
                rule.media_conditions.insert(0, outer.clone());
            }
        });
        for face in target.font_faces.iter_mut() {
            face.media_conditions.insert(0, media.clone());
        }
        for keyframes in &mut target.keyframes {
            keyframes.media_conditions.insert(0, media.clone());
        }
        for property in &mut target.property_rules {
            property.media_conditions.insert(0, media.clone());
        }
    }
}

pub(crate) fn ReparseMutatedStyleSheet(
    source: &CSSStyleSheet,
    owner: &ParsedStyleSheet,
    units: Vec<u16>,
) -> CSSStyleSheet {
    let text = String::from_utf16_lossy(&units);
    let mut replacement = ParseCSSLikeOwner(&text, owner);
    PreserveStyleSheetOwnerMetadata(source, &mut replacement);
    replacement
}

/// Insert one style rule at the CSSOM projection index while preserving a
/// current typed RuleSet owner. This is the immutable Rust equivalent of
/// Chromium's `StyleSheetContents::WrapperInsertRule` ownership update.
pub fn InsertCSSStyleSheetRule(
    sheet: &CSSStyleSheet,
    index: usize,
    rule_text: &str,
) -> Result<CSSStyleSheet, CSSStyleSheetRuleMutationError> {
    if !CSS_REGISTRY.Contains(CSSModule::CSSOMEditing) {
        return Err(CSSStyleSheetRuleMutationError::NotSupported);
    }
    let owner = sheet
        .ParsedBacking::<ParsedStyleSheet>()
        .ok_or(CSSStyleSheetRuleMutationError::MissingTypedBacking)?;
    let rules = owner.ProjectionRulesInSourceOrder();
    if index > rules.len() || index > sheet.rules.len() {
        return Err(CSSStyleSheetRuleMutationError::IndexSize);
    }

    // CSSStyleSheet::insertRule (core/css/css_style_sheet.cc) parses exactly
    // one rule with CSSParser::ParseRule (css_parser.cc:93-105): every
    // top-level rule but @charset is allowed (kTopLevelRules minus
    // kCSSAtRuleCharset), through CSSParserImpl::ParseRule, which consumes one
    // at-rule (@keyframes, @font-face, @media, @property, ...) or one
    // qualified rule and rejects trailing tokens.
    let mut allowed = crate::parser::css_parser_impl::kTopLevelRules;
    allowed.Remove(crate::parser::css_at_rule_id::CSSAtRuleID::kCSSAtRuleCharset);
    let mut contents = owner.contents.clone();
    let parsed_rule = crate::parser::css_parser_impl::CSSParserImpl::ParseRule(
        &foundation::String::FromUtf8(rule_text.as_bytes()),
        Some(owner.contents.ParserContext().as_ref()),
        crate::parser::css_nesting_type::CSSNestingType::kNone,
        None,
        Some(&mut contents),
        allowed,
    );
    if parsed_rule.is_none() {
        return Err(CSSStyleSheetRuleMutationError::Syntax);
    }

    let mut units = owner.source.Span16().unwrap_or_default().to_vec();
    let offset = if index < rules.len() {
        match rules[index] {
            ParsedProjectionRule::Style(rule) => rule.source_range.header_start,
            ParsedProjectionRule::NestedDeclarations(rule) => rule.source_range.header_start,
        }
    } else {
        units.len() as u32
    } as usize;
    if offset > units.len() {
        return Err(CSSStyleSheetRuleMutationError::MissingTypedBacking);
    }
    let mut inserted = rule_text.encode_utf16().collect::<Vec<_>>();
    inserted.push(b'\n' as u16);
    units.splice(offset..offset, inserted);
    let replacement = ReparseMutatedStyleSheet(sheet, &owner, units);
    // StyleSheetContents::WrapperInsertRule adds exactly one rule to the
    // sheet's contents (one top-level rule, or one child of the enclosing
    // group rule at the projected position); a rule the hierarchy rejects
    // (an @import after regular rules) is dropped by the reparse.
    let inserted = match replacement.ParsedBacking::<ParsedStyleSheet>() {
        Some(parsed) => {
            parsed.contents.RuleCount() == owner.contents.RuleCount() + 1
                || replacement.rules.len() == sheet.rules.len() + 1
                || replacement.keyframes.len() == sheet.keyframes.len() + 1
                || replacement.font_faces.len() == sheet.font_faces.len() + 1
                || replacement.property_rules.len() == sheet.property_rules.len() + 1
                || replacement.scopes.len() == sheet.scopes.len() + 1
        }
        None => false,
    };
    if !inserted {
        return Err(CSSStyleSheetRuleMutationError::Syntax);
    }
    Ok(replacement)
}

/// Delete one projected style rule and rebuild the typed RuleSet owner from
/// the observer's UTF-16 source range.
pub fn DeleteCSSStyleSheetRule(
    sheet: &CSSStyleSheet,
    index: usize,
) -> Result<CSSStyleSheet, CSSStyleSheetRuleMutationError> {
    if !CSS_REGISTRY.Contains(CSSModule::CSSOMEditing) {
        return Err(CSSStyleSheetRuleMutationError::NotSupported);
    }
    let owner = sheet
        .ParsedBacking::<ParsedStyleSheet>()
        .ok_or(CSSStyleSheetRuleMutationError::MissingTypedBacking)?;
    let rules = owner.ProjectionRulesInSourceOrder();
    if index >= rules.len() || index >= sheet.rules.len() {
        return Err(CSSStyleSheetRuleMutationError::IndexSize);
    }
    let range = match rules[index] {
        ParsedProjectionRule::Style(rule) => &rule.source_range,
        ParsedProjectionRule::NestedDeclarations(rule) => &rule.source_range,
    };
    let start = range.header_start as usize;
    // EndRuleBody observes the closing-brace offset; include it in deletion.
    let end = range.body_end.saturating_add(1) as usize;
    let mut units = owner.source.Span16().unwrap_or_default().to_vec();
    if start > end || end > units.len() {
        return Err(CSSStyleSheetRuleMutationError::MissingTypedBacking);
    }
    units.drain(start..end);
    let replacement = ReparseMutatedStyleSheet(sheet, &owner, units);
    if replacement.rules.len() + 1 != sheet.rules.len() {
        return Err(CSSStyleSheetRuleMutationError::Syntax);
    }
    Ok(replacement)
}

/// Parse the browser's built-in sheets with Blink's UA parser mode while
/// retaining the same typed owner used to build the CSSOM projection. Keeping
/// the mode on `ParsedStyleSheet::contents` lets StyleEngine verify that a
/// typed declaration owner is valid for its cascade origin before using it.
pub fn ParseUserAgentCSS(text: &str) -> CSSStyleSheet {
    ParseUserAgentCSSWithRole(text, cssom::CSSUserAgentStyleSheetRole::kHTML)
}

pub fn ParseUserAgentCSSWithRole(
    text: &str,
    role: cssom::CSSUserAgentStyleSheetRole,
) -> CSSStyleSheet {
    ParseUserAgentCSSIn(text, role, &Default::default())
}

pub(crate) fn ParseUserAgentCSSIn(
    text: &str,
    role: cssom::CSSUserAgentStyleSheetRole,
    allocators: &cssom::StyleSheetAllocators,
) -> CSSStyleSheet {
    let mut sheet = if role == cssom::CSSUserAgentStyleSheetRole::kOverscroll {
        // CSSDefaultStyleSheets requests this resource only for the admitted
        // internal pseudo. Keep the selector's runtime gate with this parse.
        let features = crate::parser::css_selector_parser::SelectorRuntimeFeatures {
            OverscrollGestures: true,
            ..Default::default()
        };
        let parsed = Rc::new(
            crate::parsed_style_sheet::ParseStyleSheetWithSelectorRuntimeIn(
                &foundation::String::FromUtf8In(text.as_bytes(), &allocators.strings),
                crate::parser::css_parser_mode::CSSParserMode::kUASheetMode,
                &features,
                allocators,
            ),
        );
        let mut sheet = ProjectStyleSheet(&parsed);
        sheet.AttachParsedBacking(text, parsed);
        sheet
    } else {
        ParseCSSWithMode(
            text,
            crate::parser::css_parser_mode::CSSParserMode::kUASheetMode,
            Default::default(), allocators,
        )
    };
    sheet.SetUserAgentStyleSheetRole(role);
    sheet
}

fn ParseCSSWithMode(
    text: &str,
    mode: crate::parser::css_parser_mode::CSSParserMode,
    base: CSSURLBase,
    allocators: &cssom::StyleSheetAllocators,
) -> CSSStyleSheet {
    use crate::parsed_style_sheet::{ParseStyleSheetWithContextIn, StyleSheetParserContext};
    let source = foundation::String::FromUtf8In(text.as_bytes(), &allocators.strings);
    let context = StyleSheetParserContext(mode, base);
    if context.BaseURL().AsString().is_some() && mode == crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode {
        let parsed = Rc::new(crate::parsed_style_sheet::ParseAuthorStyleSheet(
            &source, context, allocators,
        ));
        return ProjectAuthorStyleSheet(parsed);
    }
    let parsed = Rc::new(ParseStyleSheetWithContextIn(&source, context, false, allocators));
    let mut projection = ProjectStyleSheet(&parsed);
    projection.AttachParsedBacking(text, parsed);
    projection
}

/// Parse an inline declaration list through the translated Blink property
/// parser. This is the CSSOM-facing projection of
/// `CSSParserImpl::ParseInlineStyleDeclaration`; it does not use cssom's
/// legacy declaration tokenizer.
pub fn ParseCSSDeclarationList(text: &str) -> Vec<CSSDeclaration> {
    let source = foundation::String::FromUtf8(text.as_bytes());
    let properties =
        crate::parser::css_parser_impl::CSSParserImpl::ParseInlineStyleDeclaration(
            &source,
            crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
            crate::parser::css_parser_context::SecureContextMode::kInsecureContext,
            None,
        );
    ProjectPropertySet(properties.as_ref())
}

/// Canonical CSSOM write result. An unchanged/failed parse still enters the
/// custom-element style mutation scope, unlike an invalid property/priority.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CSSDeclarationMutation {
    Unchanged,
    Changed(String),
    /// Existing declaration with a source SupportsIncrementalStyle property.
    ChangedIndependent(String),
}

/// Apply a CSSOM property write through the translated Blink parser and computed style
/// property store. None rejects the property/priority before mutation scope;
/// Unchanged preserves its custom-element notification without style dirtiness.
/// cpp: AbstractPropertySetCSSStyleDeclaration::setProperty/SetPropertyInternal;
/// InlineCSSStyleDeclaration::DidMutate.
/// Retained form of the same mutation used by an element's CSSOM declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CSSInlineDeclarationMutation {
    Unchanged,
    Changed(cssom::CSSInlineStyle),
    ChangedIndependent(cssom::CSSInlineStyle),
}

pub struct ParsedInlineStyle {
    mode: crate::parser::css_parser_mode::CSSParserMode,
    properties: PropertySetRef,
    declarations: std::cell::OnceCell<RulePropertySetRef>,
}

impl ParsedInlineStyle {
    pub fn Properties(&self) -> PropertySetRef {
        self.properties.clone()
    }
    pub fn Declarations(&self) -> RulePropertySetRef {
        self.declarations
            .get_or_init(|| CSSPropertyValueSetRuleHandle::FromImmutable(self.properties.clone()))
            .clone()
    }
}

pub fn RetainInlineProperties(
    style: &cssom::CSSInlineStyle,
    properties: PropertySetRef,
    mode: crate::parser::css_parser_mode::CSSParserMode,
) -> Rc<ParsedInlineStyle> {
    let parsed = Rc::new(ParsedInlineStyle {
        mode,
        declarations: std::cell::OnceCell::new(),
        properties,
    });
    style.AttachParsedBacking(parsed.clone());
    parsed
}

/// Retain an edited inline property set as the declaration owner. Its text is
/// serialized (StylePropertySerializer::AsText) only when the DOM synchronizes
/// the style attribute for a reader: Element::SynchronizeStyleAttributeInternal
/// (core/dom/element.cc:12375-12384 at
/// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15), reached from getAttribute,
/// attribute iteration, serialization, cloning and [style] selector checks.
fn RetainLazyInlineProperties(
    properties: PropertySetRef,
    mode: crate::parser::css_parser_mode::CSSParserMode,
) -> cssom::CSSInlineStyle {
    let serialized = properties.clone();
    let style = cssom::CSSInlineStyle::FromLazySource(move || {
        let mut serialize = trace_event::span("style", "CSSOM.SerializeInlineStyle");
        serialize.set("properties", serialized.PropertyCount() as f64);
        crate::parsed_style_sheet::SerializeProperties(&serialized)
    });
    RetainInlineProperties(&style, properties, mode);
    style
}

/// Element::InlineStyle() (core/dom/element.h, ElementData::inline_style_):
/// the parsed declaration block ElementData retains. It is parsed once by
/// StyledElement::StyleAttributeChanged -> SetInlineStyleFromString
/// (core/dom/styled_element.cc) or replaced by a CSSOM write
/// (InlineCSSStyleDeclaration::DidMutate), never re-parsed by a reader.
/// Readers that already know the element's parser mode use this before
/// building a CSSOM parser context, which only a first parse needs.
pub fn RetainedInlineStyle(
    style: &cssom::CSSInlineStyle,
    mode: crate::parser::css_parser_mode::CSSParserMode,
) -> Option<Rc<ParsedInlineStyle>> {
    style
        .ParsedBacking::<ParsedInlineStyle>()
        .filter(|parsed| parsed.mode == mode)
}

pub fn ResolveInlineStyle(
    style: &cssom::CSSInlineStyle,
    mode: crate::parser::css_parser_mode::CSSParserMode,
) -> Rc<ParsedInlineStyle> {
    ResolveInlineStyleInternal(style, mode, None)
}
pub fn ResolveInlineStyleWithContext(
    style: &cssom::CSSInlineStyle,
    context: &crate::DocumentCSSOMContext,
) -> Rc<ParsedInlineStyle> {
    ResolveInlineStyleInternal(style, context.InlineMode(), Some(context))
}
fn ResolveInlineStyleInternal(
    style: &cssom::CSSInlineStyle,
    mode: crate::parser::css_parser_mode::CSSParserMode,
    context: Option<&crate::DocumentCSSOMContext>,
) -> Rc<ParsedInlineStyle> {
    let mut trace = trace_event::span("style_parser", "StyleResolver.ParseInlineStyle");
    if let Some(parsed) = style
        .ParsedBacking::<ParsedInlineStyle>()
        .filter(|p| p.mode == mode)
    {
        trace.set("cache_hit", 1.0);
        return parsed;
    }
    trace.set("cache_hit", 0.0);
    trace.set("source_bytes", style.SourceText().len() as f64);
    let properties = if style.SourceText().is_empty() {
        // Element::EnsureMutableInlineStyle creates an empty store directly;
        // no source needs tokenizing before the first CSSOM property write.
        trace.set("empty_init", 1.0);
        let owner = context.map(|context| context.DeclarationAllocator().clone()).unwrap_or_default();
        crate::css_property_value_set::ImmutableCSSPropertyValueSet::CreateIn(&[], mode, false, &owner)
    } else if let Some(context) = context {
        context.ParseInline(style.SourceTextValue())
    } else {
        crate::parser::css_parser_impl::CSSParserImpl::ParseInlineStyleDeclaration(
            style.SourceTextValue(),
            mode,
            crate::parser::css_parser_context::SecureContextMode::kInsecureContext,
            None,
        )
    };
    RetainInlineProperties(style, properties, mode)
}

fn InlineParserMode(standard_mode: bool) -> crate::parser::css_parser_mode::CSSParserMode {
    use crate::parser::css_parser_mode::CSSParserMode;
    if standard_mode {
        CSSParserMode::kHTMLStandardMode
    } else {
        CSSParserMode::kHTMLQuirksMode
    }
}

/// The unresolved CSSPropertyID of a CSSOM property name (CSSPropertyID
/// lookup in css_style_declaration.cc:121-147 CssPropertyInfo and
/// AbstractPropertySetCSSStyleDeclaration::setProperty, abstract_property_set_css_style_declaration.cc:135-157): aliases keep their
/// alias id, which SetPropertyInternal resolves. Bindings resolve a script
/// name once and pass the typed id to SetInlineCSSProperty*.
pub fn CSSOMPropertyID(name: &str) -> Option<style_values::CSSPropertyID> {
    use foundation::{String as CSSString, StringView};
use style_values::{CSSPropertyID};
    if name.starts_with("--") {
        let source = CSSString::FromUtf8(name.as_bytes());
        return (crate::parser::css_parser_impl::ParseCustomPropertyName(StringView::from(
            &source,
        ))
        .Utf8()
            == name)
            .then_some(CSSPropertyID::kVariable);
    }
    let entry = crate::css_property_names::FindProperty(name.to_ascii_lowercase().as_bytes())?;
    let id = entry.UnresolvedId();
    crate::properties::css_exposure::HasPropertyImplementation(id).then_some(id)
}

/// Read the package's existing CSSOM accepted-declaration view from its
/// retained property set. This ownership migration keeps that output contract;
/// the full CSSPropertyValueSet shorthand serializer is not yet connected.
/// AbstractPropertySetCSSStyleDeclaration::getPropertyValue
/// (abstract_property_set_css_style_declaration.cc:71-83): the name resolves
/// to a property id (a custom property by its name) and
/// `PropertySet().GetPropertyValue(id)` answers, which serializes a
/// shorthand from its longhands (CSSPropertyValueSet::SerializeShorthand), so
/// `style.borderRadius` and `getPropertyValue("outline")` read the declared
/// shorthand; "" for an unknown property.
pub fn GetInlineCSSDeclaration(
    style: &cssom::CSSInlineStyle,
    name: &str,
    standard_mode: bool,
) -> String {
    InlinePropertyValue(
        &ResolveInlineStyle(style, InlineParserMode(standard_mode)),
        name,
    )
}

pub fn GetInlineCSSDeclarationWithContext(
    style: &cssom::CSSInlineStyle,
    name: &str,
    context: &crate::DocumentCSSOMContext,
) -> String {
    InlinePropertyValue(&ResolveInlineStyleWithContext(style, context), name)
}

fn InlinePropertyValue(parsed: &ParsedInlineStyle, name: &str) -> String {
    let Some(id) = CSSOMPropertyID(name) else {
        return String::new();
    };
    if id == style_values::CSSPropertyID::kVariable {
        let custom = foundation::AtomicString::from_str(name);
        return parsed.properties.GetPropertyValue(&custom).Utf8();
    }
    parsed
        .properties
        .GetPropertyValue(crate::css_property_names::ResolveCSSPropertyID(id))
        .Utf8()
}

fn ResolveInlineStyleFor(
    style: &cssom::CSSInlineStyle,
    standard_mode: bool,
    context: Option<&crate::DocumentCSSOMContext>,
) -> Rc<ParsedInlineStyle> {
    match context {
        Some(context) => ResolveInlineStyleWithContext(style, context),
        None => ResolveInlineStyle(style, InlineParserMode(standard_mode)),
    }
}

/// AbstractPropertySetCSSStyleDeclaration::cssText
/// (core/css/abstract_property_set_css_style_declaration.cc:50-52 at
/// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): `PropertySet().AsText()`,
/// StylePropertySerializer::AsText of the element's retained declaration
/// (every declaration ends with ';'), not the authored attribute text.
/// `context` is the current Document's CSSOM context when there is one
/// (InlineCSSStyleDeclaration::ContextStyleSheet), as for the setters.
pub fn GetInlineCSSText(
    style: &cssom::CSSInlineStyle,
    standard_mode: bool,
    context: Option<&crate::DocumentCSSOMContext>,
) -> String {
    let parsed = ResolveInlineStyleFor(style, standard_mode, context);
    crate::parsed_style_sheet::SerializeProperties(&parsed.properties).to_string()
}

/// AbstractPropertySetCSSStyleDeclaration::getPropertyPriority
/// (abstract_property_set_css_style_declaration.cc:89-104): "important" when
/// `PropertySet().PropertyIsImportant(id)` (a shorthand when all its
/// longhands are), "" otherwise or for an unknown property.
pub fn GetInlineCSSPropertyPriority(
    style: &cssom::CSSInlineStyle,
    name: &str,
    standard_mode: bool,
    context: Option<&crate::DocumentCSSOMContext>,
) -> &'static str {
    let Some(id) = CSSOMPropertyID(name) else {
        return "";
    };
    let parsed = ResolveInlineStyleFor(style, standard_mode, context);
    let important = if id == style_values::CSSPropertyID::kVariable {
        let custom = foundation::AtomicString::from_str(name);
        parsed.properties.PropertyIsImportant(&custom)
    } else {
        parsed
            .properties
            .PropertyIsImportant(crate::css_property_names::ResolveCSSPropertyID(id))
    };
    if important {
        "important"
    } else {
        ""
    }
}

/// AbstractPropertySetCSSStyleDeclaration::setCSSText
/// (abstract_property_set_css_style_declaration.cc:54-69):
/// `PropertySet().ParseDeclarationList(text, ..., ContextStyleSheet())`
/// replaces every declaration, then `DidMutate(kPropertyChanged)`, which for
/// an InlineCSSStyleDeclaration is Element::InlineStyleChanged: the style
/// attribute only becomes dirty and is serialized by
/// StylePropertySerializer::AsText when it is next read
/// (Element::SynchronizeStyleAttributeInternal), so
/// `el.style.cssText = "height: 5px"` reads back as "height: 5px;". The
/// mutation is always reported (Blink notifies even an identical list).
pub fn SetInlineCSSText(
    text: &str,
    standard_mode: bool,
    context: Option<&crate::DocumentCSSOMContext>,
) -> CSSInlineDeclarationMutation {
    let mut trace = trace_event::span("style", "CSSOM.SetInlineCSSText");
    trace.set("source_bytes", text.len() as f64);
    let mode = context.map_or_else(|| InlineParserMode(standard_mode), |c| c.InlineMode());
    let source = foundation::String::FromUtf8(text.as_bytes());
    // MutableCSSPropertyValueSet::ParseDeclarationList clears the set and
    // parses the whole list with the declaration's parser mode.
    let properties = if text.is_empty() {
        let owner = context.map(|context| context.DeclarationAllocator().clone()).unwrap_or_default();
        crate::css_property_value_set::ImmutableCSSPropertyValueSet::CreateIn(&[], mode, false, &owner)
    } else if let Some(context) = context {
        context.ParseInline(&source)
    } else {
        crate::parser::css_parser_impl::CSSParserImpl::ParseInlineStyleDeclaration(
            &source,
            mode,
            crate::parser::css_parser_context::SecureContextMode::kInsecureContext,
            None,
        )
    };
    CSSInlineDeclarationMutation::Changed(RetainLazyInlineProperties(properties, mode))
}

/// DOMWindowCSS::supports(execution_context, property, value)
/// (core/css/dom_window_css.cc:43-74 at 6c1d401f): `property` resolves
/// (case-insensitively; a custom property name as kVariable) and `value`
/// parses for it into an empty declaration (CSSParser::ParseValue /
/// ParseValueForCustomProperty, the same parse a style declaration's
/// setProperty runs; `!important` is a parse error).
pub fn CSSSupportsPropertyValue(property: &str, value: &str) -> bool {
    let style = cssom::CSSInlineStyle::new("");
    !matches!(
        SetInlineCSSDeclaration(&style, property, value, "", true),
        None | Some(CSSInlineDeclarationMutation::Unchanged)
    )
}

/// DOMWindowCSS::supports(execution_context, condition_text)
/// (dom_window_css.cc:76-79) -> CSSParser::ParseSupportsCondition
/// (css_parser.cc:371-394): the condition parses as if wrapped in parentheses, the
/// whole input is consumed, and the result is supported.
pub fn CSSSupportsCondition(condition: &str) -> bool {
    use crate::parser::{
        css_parser_context::{CSSParserContext, SecureContextMode},
        css_parser_impl::{CSSParserImpl, SupportsResult},
        css_parser_mode::CSSParserMode,
        css_parser_token_stream::CSSParserTokenStream,
        css_supports_parser::CSSSupportsParser,
        css_tokenizer::CSSTokenizer,
    };
    let wrapped = foundation::String::FromUtf8(format!("({condition})").as_bytes());
    let context = CSSParserContext::FromMode(
        CSSParserMode::kHTMLStandardMode,
        SecureContextMode::kInsecureContext,
        None,
    );
    let mut parser = CSSParserImpl::new(Some(&context), None);
    let mut stream: CSSParserTokenStream<CSSTokenizer> =
        CSSParserTokenStream::new(foundation::StringView::from(&wrapped), 0);
    let mut result = CSSSupportsParser::ConsumeSupportsCondition(&mut stream, &mut parser);
    if !stream.AtEnd() {
        result = SupportsResult::kParseFailure;
    }
    result == SupportsResult::kSupported
}

/// Keep the computed style declaration owner across CSSOM -> DOM -> Style. Parsing
/// an edited value must not reparse the current declaration or discard its
/// typed result at the attribute boundary.
pub fn SetInlineCSSDeclaration(
    style: &cssom::CSSInlineStyle,
    name: &str,
    value: &str,
    priority: &str,
    standard_mode: bool,
) -> Option<CSSInlineDeclarationMutation> {
    let important = priority.eq_ignore_ascii_case("important");
    if !priority.is_empty() && !important {
        return None;
    }
    let id = CSSOMPropertyID(name)?;
    // Only a custom property needs its actual AtomicString name.
    let custom = (id == style_values::CSSPropertyID::kVariable)
        .then(|| foundation::AtomicString::from_str(name));
    Some(SetInlineCSSPropertyInternal(
        style,
        id,
        custom.as_ref(),
        &foundation::String::FromUtf8(value.as_bytes()),
        important,
        standard_mode,
        None,
    ))
}
/// AbstractPropertySetCSSStyleDeclaration::SetPropertyInternal's typed native
/// entry. The original WTF String goes straight to the actual property parser.
pub fn SetInlineCSSProperty(
    style: &cssom::CSSInlineStyle,
    id: style_values::CSSPropertyID,
    value: &foundation::String,
    important: bool,
    standard_mode: bool,
) -> CSSInlineDeclarationMutation {
    assert_ne!(
        id,
        style_values::CSSPropertyID::kVariable,
        "custom properties require their actual AtomicString name"
    );
    SetInlineCSSPropertyInternal(style, id, None, value, important, standard_mode, None)
}
/// Current-Document InlineCSSStyleDeclaration setter; ContextStyleSheet is the
/// original Document ElementSheet, not a newly fabricated parser context.
pub fn SetInlineCSSPropertyWithContext(
    style: &cssom::CSSInlineStyle,
    id: style_values::CSSPropertyID,
    value: &foundation::String,
    important: bool,
    context: &crate::DocumentCSSOMContext,
) -> CSSInlineDeclarationMutation {
    assert_ne!(
        id,
        style_values::CSSPropertyID::kVariable,
        "custom properties require their actual name"
    );
    SetInlineCSSPropertyInternal(
        style,
        id,
        None,
        value,
        important,
        context.InlineMode() == crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        Some(context),
    )
}
pub fn SetInlineCSSDeclarationWithContext(
    style: &cssom::CSSInlineStyle,
    name: &str,
    value: &str,
    priority: &str,
    context: &crate::DocumentCSSOMContext,
) -> Option<CSSInlineDeclarationMutation> {
    let important = priority.eq_ignore_ascii_case("important");
    if !priority.is_empty() && !important {
        return None;
    }
    let id = CSSOMPropertyID(name)?;
    // Only a custom property needs its actual AtomicString name.
    let custom = (id == style_values::CSSPropertyID::kVariable)
        .then(|| foundation::AtomicString::from_str(name));
    Some(SetInlineCSSPropertyInternal(
        style,
        id,
        custom.as_ref(),
        &foundation::String::FromUtf8(value.as_bytes()),
        important,
        context.InlineMode() == crate::parser::css_parser_mode::CSSParserMode::kHTMLStandardMode,
        Some(context),
    ))
}
fn SetInlineCSSPropertyInternal(
    style: &cssom::CSSInlineStyle,
    id: style_values::CSSPropertyID,
    custom_name: Option<&foundation::AtomicString>,
    value: &foundation::String,
    important: bool,
    standard_mode: bool,
    source_context: Option<&crate::DocumentCSSOMContext>,
) -> CSSInlineDeclarationMutation {
    use crate::{
        css_property_value_set::{ImmutableCSSPropertyValueSet, SetResult},
        parser::{
            css_parser_context::{CSSParserContext, SecureContextMode},
            css_parser_impl::CSSParserImpl,
        },
    };
    use foundation::{StringView};
use style_values::{CSSPropertyID};
    // Attribution boundary for AbstractPropertySetCSSStyleDeclaration::
    // SetPropertyInternal (resolve, parse, projection) inside a JS callback.
    let mut trace = trace_event::span("style", "CSSOM.SetInlineProperty");
    let mode = InlineParserMode(standard_mode);
    let resolve_trace = trace_event::span("style", "CSSOM.ResolveInlineDeclaration");
    let parsed = source_context.map_or_else(
        || ResolveInlineStyle(style, mode),
        |context| ResolveInlineStyleWithContext(style, context),
    );
    let mut properties = parsed.properties.MutableCopy();
    drop(resolve_trace);
    let parse_trace = trace_event::span("style", "CSSOM.ParseInlineValue");
    let result = if value.empty() {
        let removed = if id == CSSPropertyID::kVariable {
            properties.RemoveProperty(custom_name.expect("actual custom property name"), None)
        } else {
            properties.RemoveProperty(crate::css_property_names::ResolveCSSPropertyID(id), None)
        };
        if removed {
            SetResult::kChangedPropertySet
        } else {
            SetResult::kUnchanged
        }
    } else {
        let detached = source_context.is_none().then(|| {
            CSSParserContext::FromMode(mode, SecureContextMode::kInsecureContext, None)
        });
        let context = source_context
            .map(|source| source.ParserContext().as_ref())
            .unwrap_or_else(|| detached.as_ref().unwrap());
        let _mode_scope =
            crate::parser::css_parser_context::ParserModeOverridingScope::new(context, mode);
        if id == CSSPropertyID::kVariable {
            CSSParserImpl::ParseVariableValue(
                &mut properties,
                custom_name.expect("actual custom property name"),
                StringView::from(value),
                important,
                Some(context),
                false,
            )
        } else {
            // MutableCSSPropertyValueSet::ParseAndSetProperty -> CSSParser::
            // ParseValue (css_parser.cc:179-232): the property's fast-path
            // parser runs before the full declaration parser.
            let resolved = crate::css_property_names::ResolveCSSPropertyID(id);
            let text = StringView::from(value);
            match crate::parser::css_parser_fast_paths::MaybeParseValue(resolved, &text, mode) {
                Some(parsed) => properties.SetLonghandProperty(
                    crate::css_values::PropertyValue::new(
                        &crate::css_property_name::CSSPropertyName::new(resolved),
                        parsed,
                        important,
                        false,
                        0,
                        false,
                    ),
                ),
                None => CSSParserImpl::ParseValue(
                    &mut properties,
                    id,
                    text,
                    important,
                    Some(context),
                ),
            }
        }
    };
    drop(parse_trace);
    let _retain_trace = trace_event::span("style", "CSSOM.RetainInlineDeclaration");
    trace.set(
        "changed",
        if result >= SetResult::kModifiedExisting {
            1.0
        } else {
            0.0
        },
    );
    if result >= SetResult::kModifiedExisting {
        // The edited copy-on-write set becomes the retained declaration
        // directly (no second per-property copy). InlineCSSStyleDeclaration::
        // DidMutate only marks the style attribute dirty; its text is produced
        // by Element::SynchronizeStyleAttributeInternal when it is read.
        let immutable =
            ImmutableCSSPropertyValueSet::CreateFromVector(properties.IntoProperties(), mode, false);
        let next = RetainLazyInlineProperties(immutable, mode);
        if result == SetResult::kModifiedExisting
            && crate::properties::css_property::CSSProperty::Get(
                crate::css_property_names::ResolveCSSPropertyID(id),
            )
            .SupportsIncrementalStyle()
        {
            CSSInlineDeclarationMutation::ChangedIndependent(next)
        } else {
            CSSInlineDeclarationMutation::Changed(next)
        }
    } else {
        CSSInlineDeclarationMutation::Unchanged
    }
}

/// Element::SetInlineStyleProperty's typed value path. The native editing
/// command already owns a CSSValue; no value serialization/parsing round trip
/// is used to mutate the declaration. Attribute text is only its DOM projection.
pub fn SetInlineCSSPropertyValue(
    style: &cssom::CSSInlineStyle,
    id: style_values::CSSPropertyID,
    value: ValueRef,
    standard_mode: bool,
) -> CSSInlineDeclarationMutation {
    if !CSS_REGISTRY.HasCanonical(id) {
        return CSSInlineDeclarationMutation::Unchanged;
    }
    let mode = InlineParserMode(standard_mode);
    let parsed = ResolveInlineStyle(style, mode);
    let mut properties = parsed.properties.MutableCopy();
    if properties
        .GetPropertyCSSValue(id)
        .is_some_and(|old| old == value.as_ref())
        && !properties.PropertyIsImportant(id)
    {
        return CSSInlineDeclarationMutation::Unchanged;
    }
    properties.SetLonghandPropertyValue(id, value);
    let immutable = crate::css_property_value_set::ImmutableCSSPropertyValueSet::CreateFromVector(
        properties.IntoProperties(),
        mode,
        false,
    );
    let next = RetainLazyInlineProperties(immutable, mode);
    if crate::properties::css_property::CSSProperty::Get(id).SupportsIncrementalStyle() {
        CSSInlineDeclarationMutation::ChangedIndependent(next)
    } else {
        CSSInlineDeclarationMutation::Changed(next)
    }
}

/// Text adapter for callers that do not own a retained element declaration.
pub fn RemoveInlineCSSPropertyValue(
    style: &cssom::CSSInlineStyle,
    id: style_values::CSSPropertyID,
    standard_mode: bool,
) -> CSSInlineDeclarationMutation {
    if !CSS_REGISTRY.HasCanonical(id) {
        return CSSInlineDeclarationMutation::Unchanged;
    }
    let mode = InlineParserMode(standard_mode);
    let parsed = ResolveInlineStyle(style, mode);
    let mut properties = parsed.properties.MutableCopy();
    if !properties.RemoveProperty(id, None) {
        return CSSInlineDeclarationMutation::Unchanged;
    }
    let immutable = crate::css_property_value_set::ImmutableCSSPropertyValueSet::CreateFromVector(
        properties.IntoProperties(),
        mode,
        false,
    );
    let next = RetainLazyInlineProperties(immutable, mode);
    if crate::properties::css_property::CSSProperty::Get(id).SupportsIncrementalStyle() {
        CSSInlineDeclarationMutation::ChangedIndependent(next)
    } else {
        CSSInlineDeclarationMutation::Changed(next)
    }
}
/// Text adapter for callers that do not own a retained element declaration.
/// The CSSOM operation and its mutation classification have one implementation.
pub fn SetCSSDeclaration(
    text: &str,
    name: &str,
    value: &str,
    priority: &str,
) -> Option<CSSDeclarationMutation> {
    SetInlineCSSDeclaration(
        &cssom::CSSInlineStyle::new(text),
        name,
        value,
        priority,
        true,
    )
    .map(|result| match result {
        CSSInlineDeclarationMutation::Unchanged => CSSDeclarationMutation::Unchanged,
        CSSInlineDeclarationMutation::Changed(style) => {
            CSSDeclarationMutation::Changed(style.SourceText().into())
        }
        CSSInlineDeclarationMutation::ChangedIndependent(style) => {
            CSSDeclarationMutation::ChangedIndependent(style.SourceText().into())
        }
    })
}

/// Project style/font/keyframes/media/layer structure without replacing ownership.
/// `declarations` contains only accepted typed values and is not an exact author
/// declaration list; unsupported declarations remain in `declaration_text`.
/// DOM sets `owner_node_id` when attaching this projection to an owner node.
pub fn ProjectStyleSheet(sheet: &ParsedStyleSheet) -> CSSStyleSheet {
    let mut output = ProjectSheetMetadata(sheet);
    output.rules = ProjectStyleRules(sheet);
    output
}

fn ProjectAuthorStyleSheet(sheet: Rc<ParsedStyleSheet>) -> CSSStyleSheet {
    let mut output = ProjectSheetMetadata(&sheet);
    let mut metadata = cssom::css_style_sheet::StyleRuleMetadata::default();
    for rule in &sheet.rules {
        metadata.count += 1;
        metadata.scoped |= !rule.scope_conditions.is_empty();
        metadata.container_queries |= !rule.container_conditions.is_empty();
        metadata.media_queries |= !rule.media.is_empty();
    }
    for rule in &sheet.nested_declarations {
        metadata.count += 1;
        metadata.scoped |= !rule.scope_conditions.is_empty();
        metadata.container_queries |= !rule.container_conditions.is_empty();
        metadata.media_queries |= !rule.media.is_empty();
    }
    output.AttachDeferredRules(sheet.source.clone(), sheet, metadata, ProjectStyleRules);
    output
}

fn ProjectStyleRules(sheet: &ParsedStyleSheet) -> Vec<CSSStyleRule, memory_allocator::MemoryAllocator> {
    let owner = &sheet.allocators.projection;
    let mut rules = Vec::with_capacity_in(sheet.rules.len() + sheet.nested_declarations.len(), owner.clone());
    rules.extend(sheet.ProjectionRulesInSourceOrder().into_iter().map(|rule| match rule {
        ParsedProjectionRule::Style(rule) => ProjectStyleRule(rule, owner),
        ParsedProjectionRule::NestedDeclarations(rule) => ProjectNestedDeclarationsRule(rule, owner),
    }));
    rules
}

fn ProjectSheetMetadata(sheet: &ParsedStyleSheet) -> CSSStyleSheet {
    let mut output = CSSStyleSheet::new_in(sheet.allocators.projection.clone());
    if CSS_REGISTRY.Contains(CSSModule::Fonts) {
        output.font_faces = sheet.font_faces.iter().map(ProjectFontFaceRule).collect();
    }
    if CSS_REGISTRY.Contains(CSSModule::Animations) {
        output.keyframes = sheet.keyframes.iter().map(ProjectKeyframesRule).collect();
    }
    output.scopes = sheet
        .scopes
        .iter()
        .map(crate::rule_effect_projection::ProjectScopeRule)
        .collect();
    if CSS_REGISTRY.Contains(CSSModule::PropertyRules) {
        output.property_rules = sheet
            .property_registration_effects
            .iter()
            .filter_map(|effect| {
                crate::rule_effect_projection::ProjectPropertyRegistrationEffect(
                    effect,
                    &sheet.source,
                )
            })
            .collect();
    }
    let mut source_order = 0;
    for index in 0..sheet.contents.RuleCount() {
        AppendLayerOrder(
            &sheet.contents.RuleAt(index),
            "",
            &mut source_order,
            &mut output.layer_order,
        );
    }
    output
}

fn ProjectRuleDeclarations(
    properties: &CSSPropertyValueSetRuleHandle,
    owner: &memory_allocator::MemoryAllocator,
) -> Vec<CSSDeclaration<AllocatedString>, memory_allocator::MemoryAllocator> {
    properties.WithPropertySet(|set| {
        let mut declarations = Vec::with_capacity_in(set.PropertyCount(), owner.clone());
        declarations.extend(set.Properties().iter().map(|property| CSSDeclaration {
            property: AllocatedString::new_in(property.Name().RegisteredName().Utf8(), owner),
            value: AllocatedString::copy_in(property.Value().CssText().as_str(), owner),
            important: property.IsImportant(),
        }));
        declarations
    })
}

fn ProjectStyleRule(rule: &ParsedStyleRule, owner: &memory_allocator::MemoryAllocator) -> CSSStyleRule {
    CSSStyleRule {
        selector_text: if rule.parent_rule_for_nesting.is_some() {
            AllocatedString::copy_in(rule.rule.Selectors().SelectorsTextInternal(true, 0).as_str(), owner)
        } else {
            AllocatedString::new_in(rule.selector_source.Utf8(), owner)
        },
        declaration_text: AllocatedString::new_in(rule.declaration_source.Utf8(), owner),
        declarations: ProjectRuleDeclarations(rule.rule.Properties().as_ref(), owner),
        media_conditions: rule
            .media
            .iter()
            .map(|query| query.MediaText().Utf8())
            .collect(),
        layer_name: ProjectLayerName(&rule.layers),
        scope_conditions: rule
            .scope_conditions
            .iter()
            .map(|scope| crate::rule_effect_projection::ProjectStyleScope(scope))
            .collect(),
        container_conditions: rule
            .container_conditions
            .iter()
            .map(|set| crate::container_projection::ProjectContainerQuerySet(set))
            .collect(),
    }
}

fn ProjectNestedDeclarationsRule(rule: &ParsedNestedDeclarationsRule, owner: &memory_allocator::MemoryAllocator) -> CSSStyleRule {
    CSSStyleRule {
        selector_text: AllocatedString::copy_in(
            rule.rule.InnerStyleRule().Selectors().SelectorsTextInternal(true, 0).as_str(),
            owner,
        ),
        declaration_text: AllocatedString::copy_in(rule.declaration_source.as_str(), owner),
        declarations: ProjectRuleDeclarations(rule.rule.Properties().as_ref(), owner),
        media_conditions: rule
            .media
            .iter()
            .map(|query| query.MediaText().Utf8())
            .collect(),
        layer_name: ProjectLayerName(&rule.layers),
        scope_conditions: rule
            .scope_conditions
            .iter()
            .map(|scope| crate::rule_effect_projection::ProjectStyleScope(scope))
            .collect(),
        container_conditions: rule
            .container_conditions
            .iter()
            .map(|set| crate::container_projection::ProjectContainerQuerySet(set))
            .collect(),
    }
}
fn ProjectFontFaceRule(rule: &ParsedFontFaceRule) -> CSSFontFaceRule {
    let compiled = match rule.rule.Properties() {
        CSSPropertyValueSetRuleHandle::Immutable(set) => set
            .Properties()
            .iter()
            .map(|property| {
                (
                    style_parser::at_rule_descriptors::CSSPropertyIDAsAtRuleDescriptor(
                        property.Name().Id(),
                    ),
                    property.ValueRef(),
                )
            })
            .collect(),
        CSSPropertyValueSetRuleHandle::Mutable(set) => set
            .borrow()
            .Properties()
            .iter()
            .map(|property| {
                (
                    style_parser::at_rule_descriptors::CSSPropertyIDAsAtRuleDescriptor(
                        property.Name().Id(),
                    ),
                    property.ValueRef(),
                )
            })
            .collect(),
    };
    CSSFontFaceRule {
        compiled_descriptors: Some(cssom::CSSFontFaceDescriptorBacking::new(Rc::new(
            style_parser::font_face_descriptors::CompiledFontFaceDescriptors(compiled),
        ))),
        declaration_text: rule.declaration_source.Utf8(),
        declarations: ProjectDeclarations(rule.rule.Properties()),
        media_conditions: rule
            .media
            .iter()
            .map(|query| query.MediaText().Utf8())
            .collect(),
        layer_name: ProjectLayerName(&rule.layers),
    }
}

fn ProjectKeyframesRule(rule: &ParsedKeyframesRule) -> CSSKeyframesRule {
    CSSKeyframesRule {
        name: rule.rule.name.Utf8(),
        keyframes: rule.keyframes.iter().map(ProjectKeyframeRule).collect(),
        media_conditions: rule
            .media
            .iter()
            .map(|query| query.MediaText().Utf8())
            .collect(),
        layer_name: ProjectLayerName(&rule.layers),
    }
}

fn ProjectKeyframeRule(rule: &ParsedKeyframeRule) -> CSSKeyframeRule {
    CSSKeyframeRule {
        key_text: rule.key_source.Utf8(),
        declaration_text: rule.declaration_source.Utf8(),
        declarations: ProjectDeclarations(rule.rule.Properties().as_ref()),
    }
}

/// Shared by style, descriptor and keyframe projections. Serialize the
/// individual values, rather than asking the unfinished shorthand serializer
/// to reconstruct author source. The exact source remains in declaration_text.
pub fn ProjectDeclarations(
    properties: &CSSPropertyValueSetRuleHandle,
) -> Vec<CSSDeclaration> {
    match properties {
        CSSPropertyValueSetRuleHandle::Immutable(set) => ProjectPropertySet(set),
        CSSPropertyValueSetRuleHandle::Mutable(set) => ProjectPropertySet(&set.borrow()),
    }
}

fn ProjectPropertySet(
    properties: &CSSPropertyValueSet,
) -> Vec<CSSDeclaration> {
    properties
        .Properties()
        .iter()
        .map(|property| CSSDeclaration {
            property: property.Name().RegisteredName().Utf8(),
            value: property.Value().CssText().Utf8(),
            important: property.IsImportant(),
        })
        .collect()
}

/// A keyframe's declarations for the animation sampler. A shorthand written
/// with var() expands to longhands holding CSSPendingSubstitutionValue, whose
/// CSS text is empty (css_pending_substitution_value.cc CustomCSSText).
/// Chromium's StringKeyframe keeps the shorthand's unparsed value and resolves
/// it against the element at sampling time (string_keyframe.cc
/// SetCSSPropertyValue; css_interpolation_type.cc MaybeConvertSingle resolves
/// the pending substitution through the cascade). The sampler therefore
/// receives the shorthand once with its variable-reference text, which the
/// style cascade resolves as it resolves the original declaration, never a
/// longhand with an empty value.
pub fn ProjectKeyframeDeclarations(
    properties: &CSSPropertyValueSetRuleHandle,
) -> Vec<CSSDeclaration> {
    fn project(properties: &CSSPropertyValueSet) -> Vec<CSSDeclaration> {
        use style_parser::css_value::CSSValuePayload;
        let mut declarations = Vec::<CSSDeclaration>::new();
        let mut shorthands = Vec::new();
        for property in properties.Properties() {
            if let CSSValuePayload::kPendingSubstitutionValueClass(pending) =
                property.Value().Payload()
            {
                if shorthands.contains(&pending.shorthand) {
                    continue;
                }
                shorthands.push(pending.shorthand);
                declarations.push(CSSDeclaration {
                    property: style_parser::css_property_name::CSSPropertyName::new(
                        pending.shorthand,
                    )
                    .RegisteredName()
                    .Utf8(),
                    value: pending.value.CssText().Utf8(),
                    important: property.IsImportant(),
                });
                continue;
            }
            declarations.push(CSSDeclaration {
                property: property.Name().RegisteredName().Utf8(),
                value: property.Value().CssText().Utf8(),
                important: property.IsImportant(),
            });
        }
        declarations
    }
    match properties {
        CSSPropertyValueSetRuleHandle::Immutable(set) => project(set),
        CSSPropertyValueSetRuleHandle::Mutable(set) => project(&set.borrow()),
    }
}

fn AnonymousLayerName(source_order: u32) -> std::string::String {
    format!("__anonymous_{source_order}")
}

fn QualifiedLayerName(outer: &str, inner: &str) -> std::string::String {
    if outer.is_empty() {
        inner.to_owned()
    } else {
        format!("{outer}.{inner}")
    }
}

fn ProjectLayerName(layers: &[LayerSegment]) -> std::string::String {
    layers
        .iter()
        .map(|layer| match layer {
            LayerSegment::Named(name) => LayerNameAsString(name).Utf8(),
            LayerSegment::Anonymous(order) => AnonymousLayerName(*order),
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn AppendUnique(names: &mut Vec<std::string::String>, name: std::string::String) {
    if !names.contains(&name) {
        names.push(name);
    }
}

// Traverse already parsed rule ownership, including empty layer blocks. The
// pre-order position agrees with ParsedStyleSheet's LayerSegment identity;
// CSS text, braces and tokens are never consulted to rediscover rule structure.
fn AppendLayerOrder(
    rule: &StyleRuleBaseRef,
    parent: &str,
    source_order: &mut u32,
    layers: &mut Vec<std::string::String>,
) {
    let position = *source_order;
    *source_order += 1;
    match rule.as_ref() {
        StyleRuleBase::LayerBlock(rule) => {
            let name = if rule.GetName().len() == 1 && rule.GetName()[0].Utf8().is_empty() {
                AnonymousLayerName(position)
            } else {
                rule.GetNameAsString().Utf8()
            };
            let name = QualifiedLayerName(parent, &name);
            AppendUnique(layers, name.clone());
            for child in rule.ChildRules() {
                AppendLayerOrder(child, &name, source_order, layers);
            }
        }
        StyleRuleBase::LayerStatement(rule) => {
            for name in rule.GetNames() {
                AppendUnique(
                    layers,
                    QualifiedLayerName(parent, &LayerNameAsString(name).Utf8()),
                );
            }
        }
        StyleRuleBase::Scope(rule) => {
            for child in rule.ChildRules() {
                AppendLayerOrder(child, parent, source_order, layers);
            }
        }
        StyleRuleBase::Container(rule) if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) => {
            for child in rule.ChildRules() {
                AppendLayerOrder(child, parent, source_order, layers);
            }
        }
        StyleRuleBase::Media(rule) => {
            for child in rule.ChildRules() {
                AppendLayerOrder(child, parent, source_order, layers);
            }
        }
        StyleRuleBase::Supports(rule) => {
            // Match the production traversal's source positions for anonymous
            // layers even when a supports condition disables its descendants.
            for child in rule.ChildRules() {
                let mut ignored = Vec::new();
                AppendLayerOrder(
                    child,
                    parent,
                    source_order,
                    if rule.ConditionIsSupported() {
                        layers
                    } else {
                        &mut ignored
                    },
                );
            }
        }
        StyleRuleBase::Style(rule) => {
            if let Some(children) = rule.ChildRules() {
                for child in children.iter() {
                    AppendLayerOrder(child, parent, source_order, layers);
                }
            }
        }
        // Leaf rule kinds, including keyframe blocks, don't establish layer order.
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parser::css_parser_mode::CSSParserMode, parsed_style_sheet::ParseStyleSheet};
    use foundation::String;

    fn project(text: &str) -> CSSStyleSheet {
        ProjectStyleSheet(&ParseStyleSheet(
            &String::FromUtf8(text.as_bytes()),
            CSSParserMode::kHTMLStandardMode,
        ))
    }

    #[test]
    fn public_parse_retains_the_typed_owner_and_source_provenance() {
        let css = "/* exact source */ .item { color: red }";
        let sheet = ParseCSS(std::rc::Rc::new(weborigin::URLProvider), css);
        assert_ne!(sheet.Identity(), 0);
        assert_eq!(sheet.Revision(), 1);
        assert_eq!(sheet.SourceText(), css);
        let parsed = sheet
            .ParsedBacking::<ParsedStyleSheet>()
            .expect("translated parser result must survive its CSSOM projection");
        assert_eq!(parsed.source.Utf8(), css);
        assert_eq!(parsed.rules.len(), 1);
        let cloned = sheet.clone();
        assert!(Rc::ptr_eq(
            &parsed,
            &cloned
                .ParsedBacking::<ParsedStyleSheet>()
                .expect("clones retain the same typed owner")
        ));
        assert!(!format!("{sheet:?}").contains("parsed_backing"));
    }

    #[test]
    fn document_matching_index_does_not_grow_shared_sheet_owner() {
        let shared = cssom::StyleSheetAllocators::new(
            memory_allocator::MemoryAllocator::new("UserAgentStyleSheets"),
        );
        let page = cssom::StyleSheetAllocators::new(memory_allocator::MemoryAllocator::new("Page"));
        let sheet = ParseUserAgentCSSIn(
            ".example .child { color: red }",
            cssom::CSSUserAgentStyleSheetRole::kHTML,
            &shared,
        );
        let parsed = sheet.ParsedBacking::<ParsedStyleSheet>().unwrap();
        let medium = crate::parsed_style_sheet::CachedMediaQueryEvaluator::Screen(800.0, 600.0);
        let before = shared.parsed.stats().unwrap().live_bytes;
        let rules = parsed.BuildRuleSetIn(&medium, &page);
        assert_eq!(shared.parsed.stats().unwrap().live_bytes, before);
        assert!(page.parsed.stats().unwrap().live_bytes > 0);
        let sets = &rules.Features().attribute_invalidation;
        assert!(!sets.is_empty());
        for entry in sets.values() {
            assert_eq!(Rc::allocator(&entry.set).id(), page.parsed.id());
        }
        drop(rules);
        assert_eq!(page.parsed.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn sheet_clones_share_source_and_project_only_on_demand() {
        let root = memory_allocator::MemoryAllocator::new("StyleSheets");
        let owners = cssom::StyleSheetAllocators::new(root.clone());
        let css = ".示例 { color: red } .unused { width: 27px }";
        let sheet = ParseCSSWithBaseIn(std::rc::Rc::new(weborigin::URLProvider), css, "https://example.org/", &owners);
        let other = sheet.clone();
        let parsed = sheet.ParsedBacking::<ParsedStyleSheet>().unwrap();
        assert_eq!(parsed.source.as_str().as_ptr(), sheet.SourceText().as_ptr());
        assert_eq!(sheet.RuleCount(), 2);
        let medium = crate::parsed_style_sheet::CachedMediaQueryEvaluator::Screen(800.0, 600.0);
        let rules = parsed.BuildRuleSet(&medium);
        assert_eq!(rules.RuleCount(), 2);
        assert!(parsed.rules.iter().all(|r| !r.rule.HasParsedProperties()));
        assert_eq!(owners.projection.stats().unwrap().live_bytes, 0);

        let properties = parsed.rules[0].rule.Properties();
        assert!(Rc::ptr_eq(&properties, &parsed.rules[0].rule.Properties()));
        assert!(!parsed.rules[1].rule.HasParsedProperties());
        assert!(!sheet.HasRuleProjection());
        let rule = &sheet.rules[0];
        let declaration = &rule.declarations[0];
        for text in [&rule.selector_text, &rule.declaration_text, &declaration.property, &declaration.value] {
            assert_eq!(text.allocator().id(), owners.projection.id());
        }
        assert!(std::ptr::eq(rule, &other.rules[0]));
        assert_eq!(sheet.SourceText().as_ptr(), other.SourceText().as_ptr());
        drop((rules, properties, parsed, other, sheet));
        assert_eq!(root.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn deferred_author_blocks_preserve_offsets_and_fallback_grammar() {
        let css = r#".😀 { content: "}"; color: red; color: blue !important }
                     .complex { /* } */ width: 10px; & .child { opacity: 0.5 } }
                     .escape { content: "\7d " }
                     .tail { height: calc(2px + 3px) }"#;
        let author = ParseCSSWithBase(std::rc::Rc::new(weborigin::URLProvider), css, "https://example.org/style.css");
        let parsed = author.ParsedBacking::<ParsedStyleSheet>().unwrap();
        assert!(!parsed.rules.first().unwrap().rule.HasParsedProperties());
        assert!(parsed.rules[1].rule.HasParsedProperties());
        assert!(!parsed.rules.last().unwrap().rule.HasParsedProperties());
        let eager = ParseCSS(std::rc::Rc::new(weborigin::URLProvider), css);
        assert_eq!(author.rules, eager.rules);
        assert_eq!(author.SourceText(), css);
    }

    #[test]
    fn cssom_reparse_keeps_the_supplied_url_provider() {
        struct URLs(std::cell::Cell<usize>);
        impl IURLProvider for URLs {
            fn Resolve(&self, base: Option<&str>, value: &str) -> Option<std::string::String> {
                assert_eq!(base, Some("https://example.org/css/site.css"));
                self.0.set(self.0.get() + 1);
                Some(format!("https://assets.example.org/{value}"))
            }
            fn StrippedReferrer(&self, _: &str) -> Option<std::string::String> { None }
            fn EqualIgnoringFragment(&self, _: &str, _: &str) -> bool { false }
        }

        let urls = Rc::new(URLs(std::cell::Cell::new(0)));
        let sheet = ParseCSSWithBase(
            urls.clone(), "p{background-image:url(a.png)}", "https://example.org/css/site.css",
        );
        let parsed = sheet.ParsedBacking::<ParsedStyleSheet>().unwrap();
        // Author rules materialize declarations lazily on first access.
        assert!(sheet.rules[0].declarations[0].value.contains("https://assets.example.org/a.png"));
        let before = urls.0.get();
        assert!(before > 0);
        let edited = ParseCSSLikeOwner("p{background-image:url(b.png)}", &parsed);
        assert!(edited.rules[0].declarations[0].value.contains("https://assets.example.org/b.png"));
        assert!(urls.0.get() > before);
    }

    #[test]
    fn parse_with_base_rebases_urls_in_the_retained_typed_owner() {
        let css = "/* url(fake.png) */ .item{--raw:'url(fake.png)';background-image:url(../images/a.svg);mask-image:url(mask.svg);filter:url(#fx)}.item::before{content:url('flag')}@font-face{font-family:x;src:url('../fonts/x.woff2') format('woff2')}";
        let sheet = ParseCSSWithBase(std::rc::Rc::new(weborigin::URLProvider), css, "https://example.test/css/main/site.css");
        assert_eq!(sheet.SourceText(), css);
        let declarations = sheet
            .rules
            .iter()
            .flat_map(|rule| rule.declarations.iter())
            .map(|declaration| declaration.value.as_str())
            .collect::<Vec<_>>();
        assert!(declarations
            .iter()
            .any(|value| { value.contains("https://example.test/css/images/a.svg") }));
        assert!(declarations
            .iter()
            .any(|value| value.contains("https://example.test/css/main/mask.svg")));
        assert!(declarations
            .iter()
            .any(|value| value.contains("https://example.test/css/main/flag")));
        assert!(declarations
            .iter()
            .any(|value| value.contains("url(\"#fx\")")));
        assert!(sheet.font_faces[0].declarations.iter().any(|declaration| {
            declaration
                .value
                .contains("https://example.test/css/fonts/x.woff2")
        }));
        let parsed = sheet
            .ParsedBacking::<ParsedStyleSheet>()
            .expect("based sheet keeps its translated typed owner");
        assert_eq!(parsed.source.Utf8(), css);
        assert_eq!(
            parsed.contents.ParserContext().BaseURL(),
            &crate::css_values::KURL::FromString(
                "https://example.test/css/main/site.css"
            )
        );
    }

    #[test]
    fn user_agent_parse_retains_ua_mode_on_the_typed_owner() {
        let sheet = ParseUserAgentCSS("html { display: block }");
        let parsed = sheet
            .ParsedBacking::<ParsedStyleSheet>()
            .expect("UA projection retains its translated owner");
        assert_eq!(
            parsed.contents.ParserContext().Mode(),
            CSSParserMode::kUASheetMode
        );
    }

    #[test]
    fn absolute_path_import_is_exposed_to_the_loader() {
        let sheet = ParseCSSWithBase(
            std::rc::Rc::new(weborigin::URLProvider),
            "/* theme */ @import url(\"/cmake-docs/cmake.org/cmake/help/latest/_static/default.css\"); body { display: flex }",
            "http://127.0.0.1:9878/cmake-docs/cmake.org/cmake/help/latest/_static/cmake.css",
        );
        let requests = CSSStyleSheetImportRequests(&sheet);
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].Href(),
            "/cmake-docs/cmake.org/cmake/help/latest/_static/default.css"
        );
    }

    #[test]
    fn exact_observer_source_and_only_accepted_properties_reach_cssom() {
        let css = "/*head*/ é😀[data-v='a}b']/**/ { width: 12px; unknown-property: 8; color:red!important; color:blue; --Payload: [a;{b:'}'}]; }";
        let sheet = project(css);
        assert_eq!(sheet.rules.len(), 1);
        let rule = &sheet.rules[0];
        assert_eq!(rule.selector_text, "é😀[data-v='a}b']/**/ ");
        assert_eq!(
            rule.declaration_text,
            " width: 12px; unknown-property: 8; color:red!important; color:blue; --Payload: [a;{b:'}'}]; "
        );
        assert!(!rule
            .declarations
            .iter()
            .any(|property| property.property == "unknown-property"));
        let color = rule
            .declarations
            .iter()
            .find(|property| property.property == "color")
            .unwrap();
        assert_eq!(color.value, "red");
        assert!(color.important);
        assert!(rule
            .declarations
            .iter()
            .any(|property| property.property == "--Payload"));
        assert_eq!(sheet.owner_node_id, 0);
    }

    #[test]
    fn inline_declarations_use_the_translated_property_parser() {
        let declarations = ParseCSSDeclarationList(
            "width:12px; color:red!important; unknown-property:1; --token: calc(1px + 2px)",
        );
        assert!(declarations
            .iter()
            .any(|value| value.property == "width" && value.value == "12px"));
        assert!(declarations
            .iter()
            .any(|value| { value.property == "color" && value.value == "red" && value.important }));
        assert!(declarations.iter().any(|value| value.property == "--token"));
        assert!(!declarations
            .iter()
            .any(|value| value.property == "unknown-property"));

        let retained = cssom::CSSInlineStyle::new("margin:1px;width:12px");
        assert_eq!(GetInlineCSSDeclaration(&retained, "width", true), "12px");
        assert_eq!(
            GetInlineCSSDeclaration(&retained, "margin-top", true),
            "1px"
        );
        // Google reads absent shorthand properties during bootstrap. The
        // established CSSOM view must not enter an unavailable serializer.
        assert_eq!(
            GetInlineCSSDeclaration(&cssom::CSSInlineStyle::new(""), "margin", true),
            ""
        );

        // CSSOM writes consume the computed style SetResult, retaining source text on
        // no change and rejecting values before a DOM mutation is synthesized.
        let source = "width:200px;color:red";
        assert_eq!(
            SetCSSDeclaration(source, "width", "200px", ""),
            Some(CSSDeclarationMutation::Unchanged)
        );
        assert_eq!(
            SetCSSDeclaration(source, "width", "invalid", ""),
            Some(CSSDeclarationMutation::Unchanged)
        );
        assert_eq!(
            SetCSSDeclaration(source, "width", "10px;display:none", ""),
            Some(CSSDeclarationMutation::Unchanged)
        );
        assert_eq!(SetCSSDeclaration(source, "width", "201px", "bad"), None);
        let changed = SetCSSDeclaration(source, "WIDTH", "201px", "IMPORTANT").unwrap();
        assert_eq!(
            changed,
            CSSDeclarationMutation::ChangedIndependent(
                "width: 201px !important; color: red;".into()
            )
        );
        let shorthand = SetCSSDeclaration("margin-left:9px;color:red", "margin", "", "").unwrap();
        assert_eq!(
            shorthand,
            CSSDeclarationMutation::Changed("color: red;".into())
        );
        let custom = SetCSSDeclaration("--X:one;--x:two", "--X", "", "").unwrap();
        assert_eq!(custom, CSSDeclarationMutation::Changed("--x: two;".into()));
        let logical = SetCSSDeclaration(
            "margin-left:1px;margin-inline-start:2px",
            "margin-left",
            "1px",
            "",
        )
        .unwrap();
        assert_eq!(
            logical,
            CSSDeclarationMutation::Changed("margin-inline-start: 2px; margin-left: 1px;".into())
        );
        assert_eq!(SetCSSDeclaration("height:1px", "height", "", "bad"), None);
        assert_eq!(SetCSSDeclaration("", "not-a-property", "1px", ""), None);
        assert_eq!(
            SetCSSDeclaration("", "word-wrap", "break-word", ""),
            Some(CSSDeclarationMutation::Changed(
                "overflow-wrap: break-word;".into()
            ))
        );
    }

    #[test]
    fn layers_include_empty_blocks_statements_nested_names_and_stable_anonymous_identity() {
        let sheet = project(
            "@layer reset, theme; @layer empty {} @media screen { @layer theme { @layer base, widgets; a{width:12px} @media(min-width:700px){b{height:23px}} } } @layer { c{opacity:.5} } d{width:5px}",
        );
        assert_eq!(
            sheet.layer_order,
            [
                "reset",
                "theme",
                "empty",
                "theme.base",
                "theme.widgets",
                "__anonymous_8"
            ]
        );
        assert_eq!(sheet.rules[0].layer_name, "theme");
        assert_eq!(sheet.rules[1].layer_name, "theme");
        assert_eq!(sheet.rules[2].layer_name, "__anonymous_8");
        assert_eq!(sheet.rules[3].layer_name, "");
        assert_eq!(sheet.rules[0].media_conditions, ["screen"]);
        assert_eq!(
            sheet.rules[1].media_conditions,
            ["screen", "(min-width: 700px)"]
        );
    }

    #[test]
    fn escaped_layer_names_and_expanded_shorthands_come_from_typed_values() {
        let sheet = project(r"@layer outer { @layer a\+b.c { a{margin:1px 2px; --Accent:RED} } }");
        assert_eq!(sheet.layer_order, ["outer", r"outer.a\+b.c"]);
        assert_eq!(sheet.rules[0].layer_name, r"outer.a\+b.c");
        assert!(sheet.rules[0]
            .declarations
            .iter()
            .any(|property| property.property == "margin-left" && property.value == "2px"));
        assert!(sheet.rules[0]
            .declarations
            .iter()
            .any(|property| property.property == "--Accent" && property.value == "RED"));
    }

    #[test]
    fn font_faces_preserve_observer_body_and_project_only_accepted_descriptors() {
        let body = " /* }😀 */ font-family: 'Demo😀'; src: local(Demo Face), bogus(x), url('a}b.woff2') format(woff2); unicode-range: U+0-7F, U+4??; font-weight: 900 100; font-feature-settings:'liga' 0; font-display:swap!important; unknown-descriptor: [a;{b:'}'}]; ";
        let sheet = project(&format!(
            "@layer outer{{@media screen{{@layer fonts{{@media(min-width:700px){{@font-face{{{body}}}}}}}}}}}"
        ));
        assert_eq!(sheet.font_faces.len(), 1);
        let face = &sheet.font_faces[0];
        assert_eq!(face.declaration_text, body);
        assert_eq!(face.media_conditions, ["screen", "(min-width: 700px)"]);
        assert_eq!(face.layer_name, "outer.fonts");
        assert_eq!(sheet.layer_order, ["outer", "outer.fonts"]);
        assert!(face.declarations.iter().any(|declaration| {
            declaration.property == "font-family" && declaration.value == "Demo😀"
        }));
        assert!(face.declarations.iter().any(|declaration| {
            declaration.property == "src"
                && declaration.value == "local(\"Demo Face\"), url(\"a}b.woff2\") format(\"woff2\")"
        }));
        assert!(face.declarations.iter().any(|declaration| {
            declaration.property == "unicode-range" && declaration.value == "U+0-7F, U+400-4FF"
        }));
        assert!(face.declarations.iter().any(|declaration| {
            declaration.property == "font-weight" && declaration.value == "900 100"
        }));
        assert!(face.declarations.iter().any(|declaration| {
            declaration.property == "font-feature-settings" && declaration.value == "\"liga\" 0"
        }));
        assert!(!face.declarations.iter().any(|declaration| {
            declaration.property == "unknown-descriptor" || declaration.property == "font-display"
        }));
        assert!(face
            .declarations
            .iter()
            .all(|declaration| !declaration.important));
    }

    #[test]
    fn keyframes_preserve_exact_keys_bodies_and_accepted_typed_properties() {
        let body = "opacity:0;--Payload:[a;{b:'}😀'}];margin:1px 2px;width:8px!important;unknown-property:7;";
        let sheet = project(&format!(
            "@media screen{{@layer motion{{@media(min-width:700px){{@-webkit-keyframes f\\61 de {{ from, 50%/**/ {{{body}}} 120%{{opacity:.9}} unknown{{width:0}} to {{opacity:1}} }} @keyframes 'Quoted😀'{{entry -20%{{height:4px}}}}}}}}}}"
        ));
        assert_eq!(sheet.keyframes.len(), 2);
        let animation = &sheet.keyframes[0];
        assert_eq!(animation.name, "fade");
        assert_eq!(animation.media_conditions, ["screen", "(min-width: 700px)"]);
        assert_eq!(animation.layer_name, "motion");
        assert_eq!(animation.keyframes.len(), 2);
        let first = &animation.keyframes[0];
        assert_eq!(first.key_text, "from, 50%/**/ ");
        assert_eq!(first.declaration_text, body);
        assert!(first
            .declarations
            .iter()
            .any(|declaration| { declaration.property == "opacity" && declaration.value == "0" }));
        assert!(first.declarations.iter().any(|declaration| {
            declaration.property == "margin-left" && declaration.value == "2px"
        }));
        assert!(first.declarations.iter().any(|declaration| {
            declaration.property == "--Payload" && declaration.value == "[a;{b:'}😀'}]"
        }));
        assert!(!first.declarations.iter().any(|declaration| {
            declaration.property == "width" || declaration.property == "unknown-property"
        }));
        assert!(first
            .declarations
            .iter()
            .all(|declaration| !declaration.important));
        assert_eq!(animation.keyframes[1].key_text, "to ");
        assert_eq!(animation.keyframes[1].declaration_text, "opacity:1");
        assert_eq!(sheet.keyframes[1].name, "Quoted😀");
        assert_eq!(sheet.keyframes[1].keyframes[0].key_text, "entry -20%");
        assert_eq!(sheet.keyframes[1].layer_name, "motion");
    }

    #[test]
    fn font_and_keyframe_leaves_keep_anonymous_layer_identity_and_eof_source() {
        let sheet = project(
            "@font-face{font-family:First;src:url(first)} @keyframes first{from{opacity:0}to{opacity:1}} @layer{@font-face{font-family:Second;src:url(second)} @keyframes second{from{opacity:0}to{opacity:1}} a{width:1px}} @keyframes 'Tail😀'{from{opacity:0!important}to{opacity:1",
        );
        assert_eq!(sheet.layer_order, ["__anonymous_2"]);
        assert_eq!(sheet.rules[0].layer_name, "__anonymous_2");
        assert_eq!(sheet.font_faces[0].layer_name, "");
        assert_eq!(sheet.font_faces[1].layer_name, "__anonymous_2");
        assert_eq!(sheet.keyframes[0].name, "first");
        assert_eq!(sheet.keyframes[1].name, "second");
        assert_eq!(sheet.keyframes[1].layer_name, "__anonymous_2");
        let tail = &sheet.keyframes[2];
        assert_eq!(tail.name, "Tail😀");
        assert_eq!(tail.layer_name, "");
        assert_eq!(tail.keyframes.len(), 2);
        assert_eq!(tail.keyframes[0].declaration_text, "opacity:0!important");
        assert!(tail.keyframes[0].declarations.is_empty());
        assert_eq!(tail.keyframes[1].declaration_text, "opacity:1");
    }
}

/// Read the original ElementData inline property set. Resolving its lazy parsed
/// backing preserves the same declaration owner and avoids string inspection.
pub fn InlineCSSPropertyIsIdentifier(
    style: &cssom::CSSInlineStyle,
    id: style_values::CSSPropertyID,
    expected: style_values::CSSValueID,
    standard_mode: bool,
) -> bool {
    let parsed = ResolveInlineStyle(style, InlineParserMode(standard_mode));
    parsed
        .properties
        .GetPropertyCSSValue(id)
        .is_some_and(|value| {
            value == style_parser::css_values::identifier(expected).as_ref()
        })
}
