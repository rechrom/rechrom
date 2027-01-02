// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The CSSOM rule tree over a sheet's StyleSheetContents (Blink
//! core/css/css_rule.cc and its subclasses: css_style_rule.cc,
//! css_grouping_rule.cc, css_media_rule.cc, css_supports_rule.cc,
//! css_container_rule.cc, css_layer_block_rule.cc,
//! css_layer_statement_rule.cc, css_scope_rule.cc,
//! css_starting_style_rule.cc, css_import_rule.cc, css_namespace_rule.cc,
//! css_font_face_rule.cc, css_page_rule.cc, css_margin_rule.cc,
//! css_property_rule.cc, css_keyframes_rule.cc, css_keyframe_rule.cc,
//! css_nested_declarations_rule.cc, media_list.cc; Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//!
//! Reads name the parser's own rule objects (`StyleRuleBase`,
//! `StyleRuleKeyframe`) through StyleSheetContents::RuleAt and each group's
//! child rules: a rule is addressed by its index path from the sheet, as
//! Blink's CSSStyleSheet::item / CSSGroupingRule::Item reach
//! `ChildRules()[index]`. Nothing is copied or projected.
//!
//! Mutations follow the Blink operations (CSSStyleSheet::insertRule /
//! deleteRule, CSSGroupingRule::insertRule / deleteRule with
//! ParseRuleForInsert, CSSKeyframesRule::appendRule / deleteRule / setName,
//! CSSKeyframeRule::setKeyText, CSSStyleRule::setSelectorText, MediaList,
//! StyleRuleCSSStyleDeclaration): the same validation and exceptions, then
//! the change. Rechrom's StyleSheetContents is the immutable owner of a
//! sheet's RuleSet and CSSOM projection, so the change is applied to the
//! sheet's exact source at the rule's observed extent (SourceRuleExtent)
//! and the owner is rebuilt from it (`style_sheet_projection`'s
//! ReparseMutatedStyleSheet, the same path insertRule already took). The
//! caller installs the returned sheet through the Document's owner
//! (CSSStyleSheet::DidMutate), which advances the sheet revision and
//! invalidates style.
#![allow(non_snake_case)]

use style_model::css_registry::{CSSModule, CSS_REGISTRY};
use crate::css_markup::{SerializeIdentifier, SerializeString};
use crate::css_property_value_set::{CSSPropertyValueSet, MutableCSSPropertyValueSet};
use crate::parsed_style_sheet::{ParsedStyleSheet, SourceRuleExtent};
use crate::parser::css_at_rule_id::{CSSAtRuleID, CssAtRuleIDToString};
use crate::parser::css_nesting_type::CSSNestingType;
use crate::parser::css_parser_impl::{kTopLevelRules, CSSParserImpl};
use crate::parser::css_parser_token::{BlockType, CSSParserTokenType};
use crate::parser::css_tokenizer::CSSTokenizer;
use crate::style_rule::{LayerNameAsString, StyleRuleBase, StyleRuleBaseRef, StyleRuleRef};
use crate::style_rule_keyframe::StyleRuleKeyframe;
/// The sheet a CSSStyleSheet wraps (CSSStyleSheet::Contents()).
pub use crate::style_sheet_contents::StyleSheetContents;
use cssom::CSSStyleSheet;
use foundation::{AtomicString, String as BlinkString, StringView};
use std::rc::Rc;
use style_values::CSSPropertyID;

/// The CSSOM interface a rule's wrapper takes
/// (StyleRuleBase::CreateCSSOMWrapper, style_rule.cc).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CSSOMRuleKind {
    Style,
    Import,
    Media,
    FontFace,
    Page,
    Margin,
    Keyframes,
    Keyframe,
    Namespace,
    Supports,
    Container,
    LayerBlock,
    LayerStatement,
    Property,
    Scope,
    StartingStyle,
    NestedDeclarations,
    FontFeatureValues,
    /// A rule class Rechrom exposes only as a CSSRule (@function, @mixin,
    /// @apply, ...).
    Other,
}

impl CSSOMRuleKind {
    /// The most derived IDL interface of the wrapper.
    pub fn InterfaceName(self) -> &'static str {
        match self {
            Self::Style => "CSSStyleRule",
            Self::Import => "CSSImportRule",
            Self::Media => "CSSMediaRule",
            Self::FontFace => "CSSFontFaceRule",
            Self::Page => "CSSPageRule",
            Self::Margin => "CSSMarginRule",
            Self::Keyframes => "CSSKeyframesRule",
            Self::Keyframe => "CSSKeyframeRule",
            Self::Namespace => "CSSNamespaceRule",
            Self::Supports => "CSSSupportsRule",
            Self::Container => "CSSContainerRule",
            Self::LayerBlock => "CSSLayerBlockRule",
            Self::LayerStatement => "CSSLayerStatementRule",
            Self::Property => "CSSPropertyRule",
            Self::Scope => "CSSScopeRule",
            Self::StartingStyle => "CSSStartingStyleRule",
            Self::NestedDeclarations => "CSSNestedDeclarations",
            Self::FontFeatureValues => "CSSFontFeatureValuesRule",
            Self::Other => "CSSRule",
        }
    }

    /// CSSGroupingRule's subclasses (css_grouping_rule.h): cssRules,
    /// insertRule and deleteRule over the group's child rules.
    pub fn IsGrouping(self) -> bool {
        matches!(
            self,
            Self::Media
                | Self::Supports
                | Self::Container
                | Self::LayerBlock
                | Self::Scope
                | Self::StartingStyle
                | Self::Page
        )
    }

    /// CSSConditionRule's subclasses (css_condition_rule.h).
    pub fn IsCondition(self) -> bool {
        matches!(self, Self::Media | Self::Supports | Self::Container)
    }

    /// The rules with a `style` CSSStyleDeclaration over their property set
    /// (StyleRuleCSSStyleDeclaration and its keyframe / position-try
    /// variants).
    pub fn HasStyle(self) -> bool {
        matches!(
            self,
            Self::Style
                | Self::FontFace
                | Self::Page
                | Self::Margin
                | Self::Keyframe
                | Self::NestedDeclarations
                | Self::Property
        )
    }

    /// The rules whose MediaList is `media` (CSSMediaRule, CSSImportRule).
    pub fn HasMedia(self) -> bool {
        matches!(self, Self::Media | Self::Import)
    }
}

/// One rule object of a sheet's StyleSheetContents, as a CSSRule wrapper
/// holds it: the parser's own allocation, never a copy.
#[derive(Clone)]
pub enum CSSOMRule {
    Rule(StyleRuleBaseRef),
    Keyframe(Rc<StyleRuleKeyframe>),
}

/// CSSOM rule mutation failures, by the DOMException Blink throws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSOMRuleMutationError {
    IndexSize,
    Syntax,
    HierarchyRequest,
    InvalidState,
    NotFound,
    /// The rule's source extent is unknown (an imported sheet, a nested
    /// declarations rule): Rechrom cannot apply this change yet.
    NotSupported,
}

type MutationResult = Result<Option<CSSStyleSheet>, CSSOMRuleMutationError>;

fn Text(value: BlinkString) -> String {
    value.Utf8()
}

fn Blink(text: &str) -> BlinkString {
    BlinkString::FromUtf8(text.as_bytes())
}

fn AtomText(atom: &AtomicString) -> String {
    if atom.IsNull() {
        String::new()
    } else {
        atom.Utf8()
    }
}

fn Identifier(text: &str) -> String {
    Text(SerializeIdentifier(&Blink(text), false))
}

fn QuotedString(text: &str) -> String {
    Text(SerializeString(&Blink(text)))
}

/// The parsed owner behind a sheet's CSSOM projection.
fn Owner(sheet: &CSSStyleSheet) -> Option<Rc<ParsedStyleSheet>> {
    sheet.ParsedBacking::<ParsedStyleSheet>()
}

/// StyleSheetContents of `sheet`, or of the sheet the chain of top-level
/// @import rules `imports` loaded (CSSImportRule::styleSheet).
pub fn SheetContents(sheet: &CSSStyleSheet, imports: &[u32]) -> Option<Rc<StyleSheetContents>> {
    // A sheet with uncommitted rule edits reads its live, edited contents.
    let mut contents = match sheet.LiveEdits::<LiveStyleSheet>() {
        Some(live) => live.parsed.contents.clone(),
        None => Owner(sheet)?.contents.clone(),
    };
    for index in imports {
        if *index as usize >= contents.RuleCount() {
            return None;
        }
        let rule = contents.RuleAt(*index as usize);
        let StyleRuleBase::Import(import) = rule.as_ref() else {
            return None;
        };
        contents = import.GetStyleSheet()?;
    }
    Some(contents)
}

/// CSSStyleSheet::length (StyleSheetContents::RuleCount).
pub fn RuleCount(contents: &StyleSheetContents) -> usize {
    contents.RuleCount()
}

/// The rule at `path`: CSSStyleSheet::item(path[0]), then each group's
/// Item(path[i]).
pub fn RuleAt(contents: &StyleSheetContents, path: &[u32]) -> Option<CSSOMRule> {
    RuleChain(contents, path)?.pop()
}

/// The rules from the top-level one down to the one at `path`.
fn RuleChain(contents: &StyleSheetContents, path: &[u32]) -> Option<Vec<CSSOMRule>> {
    let (first, rest) = path.split_first()?;
    if *first as usize >= contents.RuleCount() {
        return None;
    }
    let mut chain = vec![CSSOMRule::Rule(contents.RuleAt(*first as usize))];
    for index in rest {
        let child = chain.last()?.ChildAt(*index as usize)?;
        chain.push(child);
    }
    Some(chain)
}

impl CSSOMRule {
    fn Base(&self) -> Option<&StyleRuleBase> {
        match self {
            Self::Rule(rule) => Some(rule.as_ref()),
            Self::Keyframe(_) => None,
        }
    }

    /// The identity of the rule object (wrapper caches compare it).
    pub fn Identity(&self) -> usize {
        match self {
            Self::Rule(rule) => Rc::as_ptr(rule) as usize,
            Self::Keyframe(rule) => Rc::as_ptr(rule) as usize,
        }
    }

    pub fn Kind(&self) -> CSSOMRuleKind {
        let Self::Rule(rule) = self else {
            return CSSOMRuleKind::Keyframe;
        };
        match rule.as_ref() {
            StyleRuleBase::Style(_) => CSSOMRuleKind::Style,
            StyleRuleBase::Import(_) => CSSOMRuleKind::Import,
            StyleRuleBase::Media(_) => CSSOMRuleKind::Media,
            StyleRuleBase::FontFace(_) if CSS_REGISTRY.Contains(CSSModule::Fonts) => CSSOMRuleKind::FontFace,
            StyleRuleBase::Page(_) => CSSOMRuleKind::Page,
            StyleRuleBase::PageMargin(_) => CSSOMRuleKind::Margin,
            StyleRuleBase::Keyframes(_) => CSSOMRuleKind::Keyframes,
            StyleRuleBase::Keyframe(_) => CSSOMRuleKind::Keyframe,
            StyleRuleBase::Namespace(_) => CSSOMRuleKind::Namespace,
            StyleRuleBase::Supports(_) => CSSOMRuleKind::Supports,
            StyleRuleBase::Container(_) if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) => CSSOMRuleKind::Container,
            StyleRuleBase::LayerBlock(_) => CSSOMRuleKind::LayerBlock,
            StyleRuleBase::LayerStatement(_) => CSSOMRuleKind::LayerStatement,
            StyleRuleBase::Property(_) => CSSOMRuleKind::Property,
            StyleRuleBase::Scope(_) => CSSOMRuleKind::Scope,
            StyleRuleBase::StartingStyle(_) => CSSOMRuleKind::StartingStyle,
            StyleRuleBase::NestedDeclarations(_) => CSSOMRuleKind::NestedDeclarations,
            StyleRuleBase::FontFeatureValues(_) if CSS_REGISTRY.Contains(CSSModule::Fonts) => CSSOMRuleKind::FontFeatureValues,
            _ => CSSOMRuleKind::Other,
        }
    }

    /// CSSRule::type() (css_rule.h): the legacy constant for the rule
    /// classes CSSOM numbered (STYLE_RULE ... FONT_FEATURE_VALUES_RULE),
    /// 0 for every newer one (cssom-1 #dom-cssrule-type).
    pub fn Type(&self) -> u16 {
        match self.Kind() {
            CSSOMRuleKind::Style => 1,
            CSSOMRuleKind::Import => 3,
            CSSOMRuleKind::Media => 4,
            CSSOMRuleKind::FontFace => 5,
            CSSOMRuleKind::Page => 6,
            CSSOMRuleKind::Keyframes => 7,
            CSSOMRuleKind::Keyframe => 8,
            CSSOMRuleKind::Margin => 9,
            CSSOMRuleKind::Namespace => 10,
            CSSOMRuleKind::Supports => 12,
            CSSOMRuleKind::FontFeatureValues => 14,
            _ => 0,
        }
    }

    /// The child rules a CSSRuleList of this rule lists: a group's
    /// ChildRules(), a style rule's nested rules, a keyframes rule's
    /// keyframes. `None` for a rule without a rule list.
    pub fn ChildRules(&self) -> Option<Vec<CSSOMRule>> {
        let rule = self.Base()?;
        if let StyleRuleBase::Keyframes(keyframes) = rule {
            return Some(keyframes.keys.iter().cloned().map(CSSOMRule::Keyframe).collect());
        }
        if let StyleRuleBase::Style(style) = rule {
            return Some(
                style
                    .ChildRules()
                    .map(|children| children.iter().cloned().map(CSSOMRule::Rule).collect())
                    .unwrap_or_default(),
            );
        }
        if !self.Kind().IsGrouping() {
            return None;
        }
        Some(
            rule.AsGroup()?
                .ChildRules()
                .iter()
                .cloned()
                .map(CSSOMRule::Rule)
                .collect(),
        )
    }

    pub fn ChildCount(&self) -> Option<usize> {
        let rule = self.Base()?;
        match rule {
            StyleRuleBase::Keyframes(keyframes) => Some(keyframes.keys.len()),
            StyleRuleBase::Style(style) => Some(style.ChildRules().map_or(0, |children| children.len())),
            _ if self.Kind().IsGrouping() => Some(rule.AsGroup()?.ChildRules().len()),
            _ => None,
        }
    }

    pub fn ChildAt(&self, index: usize) -> Option<CSSOMRule> {
        let rule = self.Base()?;
        match rule {
            StyleRuleBase::Keyframes(keyframes) => {
                keyframes.keys.get(index).cloned().map(CSSOMRule::Keyframe)
            }
            StyleRuleBase::Style(style) => style
                .ChildRules()
                .and_then(|children| children.get(index).cloned())
                .map(CSSOMRule::Rule),
            _ if self.Kind().IsGrouping() => {
                rule.AsGroup()?.ChildRules().get(index).cloned().map(CSSOMRule::Rule)
            }
            _ => None,
        }
    }

    /// The rule's CSSPropertyValueSet (the set StyleRuleCSSStyleDeclaration
    /// wraps), lent to `read`.
    pub fn WithProperties<R>(&self, read: impl FnOnce(&CSSPropertyValueSet) -> R) -> Option<R> {
        match self {
            Self::Keyframe(keyframe) => Some(keyframe.Properties().WithPropertySet(read)),
            Self::Rule(rule) => match rule.as_ref() {
                StyleRuleBase::Style(style) => Some(style.Properties().WithPropertySet(read)),
                StyleRuleBase::Keyframe(keyframe) => {
                    Some(keyframe.Properties().WithPropertySet(read))
                }
                StyleRuleBase::FontFace(face) if CSS_REGISTRY.Contains(CSSModule::Fonts) => Some(face.Properties().WithPropertySet(read)),
                StyleRuleBase::Page(page) => Some(page.Properties().WithPropertySet(read)),
                StyleRuleBase::PageMargin(margin) => {
                    Some(margin.Properties().WithPropertySet(read))
                }
                StyleRuleBase::Property(property) => {
                    Some(property.Properties().WithPropertySet(read))
                }
                StyleRuleBase::NestedDeclarations(nested) => {
                    Some(nested.Properties().WithPropertySet(read))
                }
                _ => None,
            },
        }
    }

    /// CSSPropertyValueSet::AsText of the rule's declarations.
    pub fn DeclarationsText(&self) -> Option<String> {
        self.WithProperties(|set| Text(set.AsText()))
    }

    /// AbstractPropertySetCSSStyleDeclaration::length / item: one name per
    /// declared property (longhands of a shorthand, custom properties by
    /// their name).
    pub fn PropertyNames(&self) -> Vec<String> {
        self.WithProperties(|set| {
            set.Properties()
                .iter()
                .map(|property| AtomText(&property.Name().RegisteredName()))
                .collect()
        })
        .unwrap_or_default()
    }

    /// AbstractPropertySetCSSStyleDeclaration::getPropertyValue over the
    /// rule's set (a shorthand serializes from its longhands).
    pub fn PropertyValue(&self, name: &str) -> String {
        self.WithProperties(|set| PropertyValueIn(set, name)).unwrap_or_default()
    }

    /// AbstractPropertySetCSSStyleDeclaration::getPropertyPriority.
    pub fn PropertyIsImportant(&self, name: &str) -> bool {
        self.WithProperties(|set| match PropertyKeyFor(name) {
            Some(PropertyName::Custom(atom)) => set.PropertyIsImportant(&atom),
            Some(PropertyName::Id(id)) => set.PropertyIsImportant(id),
            None => false,
        })
        .unwrap_or(false)
    }

    /// CSSStyleRule::selectorText (StyleRule::SelectorsText) and
    /// CSSPageRule::selectorText.
    pub fn SelectorText(&self) -> Option<String> {
        match self.Base()? {
            StyleRuleBase::Style(style) => Some(Text(style.SelectorsText())),
            StyleRuleBase::Page(page) => Some(Text(page.SelectorList().SelectorsText())),
            _ => None,
        }
    }

    /// The MediaQuerySet's queries (MediaList::item), each its CssText.
    pub fn MediaQueries(&self) -> Option<Vec<String>> {
        match self.Base()? {
            StyleRuleBase::Media(media) => Some(
                media
                    .MediaQueries()
                    .map(|set| set.QueryVector().iter().map(|query| Text(query.CssText())).collect())
                    .unwrap_or_default(),
            ),
            StyleRuleBase::Import(import) => Some(
                import
                    .MediaQueries()
                    .QueryVector()
                    .iter()
                    .map(|query| Text(query.CssText()))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// MediaQuerySet::MediaText (MediaList::mediaText).
    pub fn MediaText(&self) -> Option<String> {
        Some(self.MediaQueries()?.join(", "))
    }

    /// CSSConditionRule::conditionText.
    pub fn ConditionText(&self) -> Option<String> {
        match self.Base()? {
            StyleRuleBase::Media(_) => self.MediaText(),
            StyleRuleBase::Supports(supports) => Some(Text(supports.ConditionText())),
            StyleRuleBase::Container(container) if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) => {
                Some(Text(container.GetContainerQuerySet().ToString()))
            }
            _ => None,
        }
    }

    /// CSSContainerRule::containerName: the single query's serialized
    /// name, "" otherwise.
    pub fn ContainerName(&self) -> Option<String> {
        if !CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            return None;
        }
        let StyleRuleBase::Container(container) = self.Base()? else {
            return None;
        };
        Some(
            container
                .GetContainerQuerySet()
                .SingleQuery()
                .map(|query| AtomText(&query.SelectorName()))
                .filter(|name| !name.is_empty())
                .map(|name| Identifier(&name))
                .unwrap_or_default(),
        )
    }

    /// CSSContainerRule::containerQuery.
    pub fn ContainerQuery(&self) -> Option<String> {
        if !CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            return None;
        }
        let StyleRuleBase::Container(container) = self.Base()? else {
            return None;
        };
        Some(
            container
                .GetContainerQuerySet()
                .SingleQuery()
                .and_then(|query| query.Query().map(|query| Text(query.Serialize())))
                .unwrap_or_default(),
        )
    }

    /// CSSKeyframesRule::name, CSSLayerBlockRule::name,
    /// CSSPropertyRule::name, CSSMarginRule::name.
    pub fn Name(&self) -> Option<String> {
        match self.Base()? {
            StyleRuleBase::Keyframes(keyframes) => Some(AtomText(&keyframes.name)),
            StyleRuleBase::LayerBlock(layer) => Some(Text(layer.GetNameAsString())),
            StyleRuleBase::Property(property) => Some(Text(property.GetName().clone())),
            StyleRuleBase::PageMargin(margin) => {
                Some(CssAtRuleIDToString(margin.ID()).unwrap_or_default().to_owned())
            }
            _ => None,
        }
    }

    /// CSSKeyframeRule::keyText.
    pub fn KeyText(&self) -> Option<String> {
        match self {
            Self::Keyframe(keyframe) => Some(Text(keyframe.KeyText())),
            Self::Rule(rule) => match rule.as_ref() {
                StyleRuleBase::Keyframe(keyframe) => Some(Text(keyframe.KeyText())),
                _ => None,
            },
        }
    }

    /// StyleRuleKeyframes::FindKeyframeIndex: the last keyframe whose keys
    /// equal the parsed `key` list.
    pub fn FindKeyframe(&self, contents: &StyleSheetContents, key: &str) -> Option<usize> {
        if !CSS_REGISTRY.Contains(CSSModule::Animations) {
            return None;
        }
        let StyleRuleBase::Keyframes(keyframes) = self.Base()? else {
            return None;
        };
        let keys = CSSParserImpl::ParseKeyframeKeyList(
            Some(contents.ParserContext().as_ref()),
            &Blink(key),
        )?;
        keyframes.keys.iter().rposition(|keyframe| keyframe.Keys() == keys.as_slice())
    }

    /// CSSLayerStatementRule::nameList.
    pub fn LayerNameList(&self) -> Option<Vec<String>> {
        let StyleRuleBase::LayerStatement(statement) = self.Base()? else {
            return None;
        };
        Some(statement.GetNamesAsStrings().into_iter().map(Text).collect())
    }

    /// CSSImportRule::href.
    pub fn Href(&self) -> Option<String> {
        let StyleRuleBase::Import(import) = self.Base()? else {
            return None;
        };
        Some(Text(import.Href()))
    }

    /// CSSImportRule::layerName: null for an unlayered import.
    pub fn ImportLayerName(&self) -> Option<Option<String>> {
        let StyleRuleBase::Import(import) = self.Base()? else {
            return None;
        };
        Some(import.IsLayered().then(|| Text(import.GetLayerNameAsString())))
    }

    /// CSSImportRule::supportsText: null without supports().
    pub fn ImportSupportsText(&self) -> Option<Option<String>> {
        let StyleRuleBase::Import(import) = self.Base()? else {
            return None;
        };
        let supports = import.GetSupportsString();
        Some((!supports.IsNull()).then(|| Text(supports)))
    }

    /// Whether the import rule's sheet has loaded (CSSImportRule::styleSheet
    /// is null before).
    pub fn ImportHasStyleSheet(&self) -> bool {
        matches!(self.Base(), Some(StyleRuleBase::Import(import)) if import.GetStyleSheet().is_some())
    }

    /// CSSNamespaceRule::namespaceURI.
    pub fn NamespaceURI(&self) -> Option<String> {
        let StyleRuleBase::Namespace(namespace) = self.Base()? else {
            return None;
        };
        Some(AtomText(&namespace.Uri()))
    }

    /// CSSNamespaceRule::prefix.
    pub fn NamespacePrefix(&self) -> Option<String> {
        let StyleRuleBase::Namespace(namespace) = self.Base()? else {
            return None;
        };
        Some(AtomText(&namespace.Prefix()))
    }

    /// CSSPropertyRule::syntax: the string value, null without one.
    pub fn PropertySyntax(&self) -> Option<Option<String>> {
        let StyleRuleBase::Property(property) = self.Base()? else {
            return None;
        };
        Some(property.GetSyntax().map(|syntax| {
            let text = Text(syntax.CssText());
            // To<CSSStringValue>(*syntax).Value(): the unquoted string.
            UnquoteCSSString(&text)
        }))
    }

    /// CSSPropertyRule::inherits.
    pub fn PropertyInherits(&self) -> Option<bool> {
        let StyleRuleBase::Property(property) = self.Base()? else {
            return None;
        };
        Some(property.Inherits().is_some_and(|inherits| Text(inherits.CssText()) == "true"))
    }

    /// CSSPropertyRule::initialValue: null without one.
    pub fn PropertyInitialValue(&self) -> Option<Option<String>> {
        let StyleRuleBase::Property(property) = self.Base()? else {
            return None;
        };
        Some(property.GetInitialValue().map(|initial| Text(initial.CssText())))
    }

    /// CSSScopeRule::start: the <scope-start> selectors, null when implicit.
    pub fn ScopeStart(&self) -> Option<Option<String>> {
        let StyleRuleBase::Scope(scope) = self.Base()? else {
            return None;
        };
        Some(scope.GetStyleScope().From().map(|from| Text(from.SelectorsText())))
    }

    /// CSSScopeRule::end.
    pub fn ScopeEnd(&self) -> Option<Option<String>> {
        let StyleRuleBase::Scope(scope) = self.Base()? else {
            return None;
        };
        Some(scope.GetStyleScope().To().map(|to| Text(to.SelectorsText())))
    }

    // css_grouping_rule.cc:313-325 CSSGroupingRule::AppendCSSTextForItems.
    fn AppendCSSTextForItems(&self, result: &mut String) {
        result.push_str(" {\n");
        for child in self.ChildRules().unwrap_or_default() {
            let text = child.CssText();
            if !text.is_empty() {
                result.push_str("  ");
                result.push_str(&text);
                result.push('\n');
            }
        }
        result.push('}');
    }

    /// CSSRule::cssText of each rule class.
    pub fn CssText(&self) -> String {
        let rule = match self {
            Self::Keyframe(keyframe) => return Text(keyframe.CssText()),
            Self::Rule(rule) => rule,
        };
        let declarations = || self.DeclarationsText().unwrap_or_default();
        let mut result = String::new();
        match rule.as_ref() {
            // css_style_rule.cc CSSStyleRule::cssText.
            StyleRuleBase::Style(style) => {
                result.push_str(&Text(style.SelectorsText()));
                result.push_str(" {");
                let decls = declarations();
                let mut rules = String::new();
                for child in self.ChildRules().unwrap_or_default() {
                    let text = child.CssText();
                    if !text.is_empty() {
                        rules.push_str("\n  ");
                        rules.push_str(&text);
                    }
                }
                if decls.is_empty() && rules.is_empty() {
                    result.push_str(" }");
                } else if rules.is_empty() {
                    result.push(' ');
                    result.push_str(&decls);
                    result.push_str(" }");
                } else {
                    if !decls.is_empty() {
                        result.push_str("\n  ");
                        result.push_str(&decls);
                    }
                    result.push_str(&rules);
                    result.push_str("\n}");
                }
            }
            // css_media_rule.cc CSSMediaRule::cssText.
            StyleRuleBase::Media(media) => {
                result.push_str("@media");
                if let Some(queries) = media.MediaQueries() {
                    result.push(' ');
                    result.push_str(&Text(queries.MediaText()));
                }
                self.AppendCSSTextForItems(&mut result);
            }
            // css_supports_rule.cc CSSSupportsRule::cssText.
            StyleRuleBase::Supports(supports) => {
                result.push_str("@supports ");
                result.push_str(&Text(supports.ConditionText()));
                self.AppendCSSTextForItems(&mut result);
            }
            // css_container_rule.cc CSSContainerRule::cssText.
            StyleRuleBase::Container(container) if CSS_REGISTRY.Contains(CSSModule::ContainerQueries) => {
                result.push_str("@container ");
                result.push_str(&Text(container.GetContainerQuerySet().ToString()));
                self.AppendCSSTextForItems(&mut result);
            }
            // css_layer_block_rule.cc CSSLayerBlockRule::cssText.
            StyleRuleBase::LayerBlock(layer) => {
                result.push_str("@layer");
                let name = Text(layer.GetNameAsString());
                if !name.is_empty() {
                    result.push(' ');
                    result.push_str(&name);
                }
                self.AppendCSSTextForItems(&mut result);
            }
            // css_layer_statement_rule.cc CSSLayerStatementRule::cssText.
            StyleRuleBase::LayerStatement(statement) => {
                result.push_str("@layer ");
                let names: Vec<String> =
                    statement.GetNames().iter().map(|name| Text(LayerNameAsString(name))).collect();
                result.push_str(&names.join(", "));
                result.push(';');
            }
            // css_scope_rule.cc CSSScopeRule::cssText / PreludeText.
            StyleRuleBase::Scope(scope) => {
                result.push_str("@scope");
                let style_scope = scope.GetStyleScope();
                let mut prelude = String::new();
                if !style_scope.IsImplicit() {
                    prelude.push('(');
                    if let Some(from) = style_scope.From() {
                        prelude.push_str(&Text(from.SelectorsText()));
                    }
                    prelude.push(')');
                }
                if let Some(to) = style_scope.To() {
                    if !prelude.is_empty() {
                        prelude.push(' ');
                    }
                    prelude.push_str("to (");
                    prelude.push_str(&Text(to.SelectorsText()));
                    prelude.push(')');
                }
                if !prelude.is_empty() {
                    result.push(' ');
                    result.push_str(&prelude);
                }
                self.AppendCSSTextForItems(&mut result);
            }
            // css_starting_style_rule.cc CSSStartingStyleRule::cssText.
            StyleRuleBase::StartingStyle(_) => {
                result.push_str("@starting-style");
                self.AppendCSSTextForItems(&mut result);
            }
            StyleRuleBase::Import(_) => {
                return ImportCssText(rule, self.MediaText().unwrap_or_default().as_str());
            }
            // css_namespace_rule.cc CSSNamespaceRule::cssText.
            StyleRuleBase::Namespace(namespace) => {
                result.push_str("@namespace ");
                let prefix = AtomText(&namespace.Prefix());
                result.push_str(&Identifier(&prefix));
                if !prefix.is_empty() {
                    result.push(' ');
                }
                result.push_str("url(");
                result.push_str(&QuotedString(&AtomText(&namespace.Uri())));
                result.push_str(");");
            }
            // css_font_face_rule.cc CSSFontFaceRule::cssText.
            StyleRuleBase::FontFace(_) if CSS_REGISTRY.Contains(CSSModule::Fonts) => {
                result.push_str("@font-face { ");
                let decls = declarations();
                result.push_str(&decls);
                if !decls.is_empty() {
                    result.push(' ');
                }
                result.push('}');
            }
            // css_page_rule.cc CSSPageRule::cssText.
            StyleRuleBase::Page(page) => {
                result.push_str("@page ");
                let selectors = Text(page.SelectorList().SelectorsText());
                result.push_str(&selectors);
                if !selectors.is_empty() {
                    result.push(' ');
                }
                result.push_str("{ ");
                let decls = declarations();
                result.push_str(&decls);
                if !decls.is_empty() {
                    result.push(' ');
                }
                for child in self.ChildRules().unwrap_or_default() {
                    result.push_str(&child.CssText());
                    result.push(' ');
                }
                result.push('}');
            }
            // css_margin_rule.cc CSSMarginRule::cssText.
            StyleRuleBase::PageMargin(margin) => {
                result.push('@');
                result.push_str(CssAtRuleIDToString(margin.ID()).unwrap_or_default());
                result.push_str(" { ");
                let decls = declarations();
                result.push_str(&decls);
                if !decls.is_empty() {
                    result.push(' ');
                }
                result.push('}');
            }
            // css_property_rule.cc CSSPropertyRule::cssText.
            StyleRuleBase::Property(property) => {
                result.push_str("@property ");
                result.push_str(&Text(SerializeIdentifier(property.GetName(), false)));
                result.push_str(" { ");
                if let Some(syntax) = property.GetSyntax() {
                    result.push_str("syntax: ");
                    result.push_str(&Text(syntax.CssText()));
                    result.push_str("; ");
                }
                if let Some(inherits) = property.Inherits() {
                    result.push_str("inherits: ");
                    result.push_str(&Text(inherits.CssText()));
                    result.push_str("; ");
                }
                if let Some(initial) = property.GetInitialValue() {
                    result.push_str("initial-value: ");
                    result.push_str(&Text(initial.CssText()));
                    result.push_str("; ");
                }
                result.push('}');
            }
            // css_keyframes_rule.cc CSSKeyframesRule::cssText.
            StyleRuleBase::Keyframes(keyframes) => {
                result.push_str(if keyframes.vendor_prefixed {
                    "@-webkit-keyframes "
                } else {
                    "@keyframes "
                });
                result.push_str(&Identifier(&AtomText(&keyframes.name)));
                result.push_str(" { \n");
                for keyframe in &keyframes.keys {
                    result.push_str("  ");
                    result.push_str(&Text(keyframe.CssText()));
                    result.push('\n');
                }
                result.push('}');
            }
            StyleRuleBase::Keyframe(keyframe) => return Text(keyframe.CssText()),
            // css_nested_declarations_rule.cc CSSNestedDeclarationsRule::cssText.
            StyleRuleBase::NestedDeclarations(_) => return declarations(),
            _ => {}
        }
        result
    }
}

// css_import_rule.cc CSSImportRule::cssText, with `media_text` as the
// MediaQuerySet's text (MediaList mutations rewrite it).
fn ImportCssText(rule: &StyleRuleBase, media_text: &str) -> String {
    let StyleRuleBase::Import(import) = rule else {
        return String::new();
    };
    let mut result = String::from("@import ");
    // SerializeURI(href, modifiers): url("href").
    result.push_str("url(");
    result.push_str(&QuotedString(&Text(import.Href())));
    result.push(')');
    if import.IsLayered() {
        result.push_str(" layer");
        let layer = Text(import.GetLayerNameAsString());
        if !layer.is_empty() {
            result.push('(');
            result.push_str(&layer);
            result.push(')');
        }
    }
    let supports = import.GetSupportsString();
    if !supports.IsNull() {
        result.push_str(" supports(");
        result.push_str(&Text(supports));
        result.push(')');
    }
    if !media_text.is_empty() {
        result.push(' ');
        result.push_str(media_text);
    }
    result.push(';');
    result
}

/// A CSS string token's value (the syntax descriptor serializes quoted).
fn UnquoteCSSString(text: &str) -> String {
    let source = Blink(text);
    let mut tokenizer = CSSTokenizer::new(StringView::from(&source), 0);
    let token = tokenizer.TokenizeSingle();
    if token.GetType() == CSSParserTokenType::kStringToken {
        Text(token.Value().ToString())
    } else {
        text.to_owned()
    }
}

enum PropertyName {
    Id(CSSPropertyID),
    Custom(AtomicString),
}

fn PropertyKeyFor(name: &str) -> Option<PropertyName> {
    let id = crate::style_sheet_projection::CSSOMPropertyID(name)?;
    Some(if id == CSSPropertyID::kVariable {
        PropertyName::Custom(AtomicString::from_str(name))
    } else {
        PropertyName::Id(id)
    })
}

fn PropertyValueIn(set: &CSSPropertyValueSet, name: &str) -> String {
    let value = match PropertyKeyFor(name) {
        Some(PropertyName::Custom(atom)) => Text(set.GetPropertyValue(&atom)),
        Some(PropertyName::Id(id)) => Text(set.GetPropertyValue(id)),
        None => String::new(),
    };
    if !value.is_empty() {
        return value;
    }
    // A descriptor stored under its own name (@font-face src, ...).
    set.Properties()
        .iter()
        .rev()
        .find(|property| property.Name().RegisteredName().EqualsUtf8(name))
        .map_or_else(String::new, |property| Text(property.Value().CssText()))
}

// ---------------------------------------------------------------------------
// Source extents and the rebuilt owner.

/// The rule chain at `path` with the source extent of its last rule.
fn ExtentAt(
    owner: &ParsedStyleSheet,
    path: &[u32],
) -> Option<(Vec<CSSOMRule>, SourceRuleExtent)> {
    let contents = &owner.contents;
    if owner.RuleExtents().len() != contents.RuleCount() {
        return None;
    }
    let chain = RuleChain(contents, path)?;
    let mut extent = owner.RuleExtents().get(path[0] as usize)?.clone();
    for (depth, index) in path.iter().enumerate().skip(1) {
        let parent = &chain[depth - 1];
        extent = ChildExtent(parent, &extent, *index as usize)?;
    }
    Some((chain, extent))
}

/// The extents of `parent`'s children: one per child rule but nested
/// declarations rules, which the parser records as declarations.
fn ChildExtents(parent: &CSSOMRule, extent: &SourceRuleExtent) -> Option<Vec<Option<SourceRuleExtent>>> {
    let node = extent.source.as_ref()?;
    let children = parent.ChildRules()?;
    let ruled = children
        .iter()
        .filter(|child| child.Kind() != CSSOMRuleKind::NestedDeclarations)
        .count();
    if ruled != node.children.len() {
        return None;
    }
    let mut extents = node.children.iter();
    Some(
        children
            .iter()
            .map(|child| {
                if child.Kind() == CSSOMRuleKind::NestedDeclarations {
                    None
                } else {
                    extents.next().cloned()
                }
            })
            .collect(),
    )
}

fn ChildExtent(parent: &CSSOMRule, extent: &SourceRuleExtent, index: usize) -> Option<SourceRuleExtent> {
    ChildExtents(parent, extent)?.into_iter().nth(index).flatten()
}

fn SourceUnits(owner: &ParsedStyleSheet) -> Vec<u16> {
    owner.source.Span16().unwrap_or_default().to_vec()
}

/// The tokens that close what `text` leaves open at its end (an
/// unterminated block, function or comment), and whether its last
/// significant top-level token ends a statement (`;` or `}`).
fn OpenConstructClosers(text: &[u16]) -> (Vec<u16>, bool) {
    let source = BlinkString::from_utf16(text);
    let mut tokenizer = CSSTokenizer::new(StringView::from(&source), 0);
    let mut closers: Vec<u16> = Vec::new();
    let mut statement_closed = true;
    let mut open_comment = false;
    loop {
        let token = tokenizer.TokenizeSingleWithComments();
        let kind = token.GetType();
        if token.IsEOF() {
            break;
        }
        open_comment = false;
        match kind {
            CSSParserTokenType::kWhitespaceToken => continue,
            CSSParserTokenType::kCommentToken => {
                // An unterminated comment runs to the end of the source.
                let end = tokenizer.Offset() as usize;
                let ends_closed = end >= 2 && text.get(end - 2..end) == Some(&[b'*' as u16, b'/' as u16][..]);
                open_comment = !ends_closed;
                continue;
            }
            _ => {}
        }
        match token.GetBlockType() {
            BlockType::kBlockStart => closers.push(match kind {
                CSSParserTokenType::kLeftBraceToken => b'}' as u16,
                CSSParserTokenType::kLeftBracketToken => b']' as u16,
                _ => b')' as u16,
            }),
            BlockType::kBlockEnd => {
                closers.pop();
            }
            BlockType::kNotBlock => {}
        }
        if closers.is_empty() {
            statement_closed = matches!(
                kind,
                CSSParserTokenType::kSemicolonToken | CSSParserTokenType::kRightBraceToken
            );
        }
    }
    let mut result = Vec::new();
    if open_comment {
        result.extend_from_slice(&[b'*' as u16, b'/' as u16]);
    }
    result.extend(closers.into_iter().rev());
    (result, statement_closed)
}

/// `rule_text` as a self-contained rule: what the parser closed at its end
/// (CSSParser::ParseRule accepts an unterminated last block) is closed, so
/// the rule cannot swallow the source after it.
fn ClosedRuleText(rule_text: &str) -> Vec<u16> {
    let mut units: Vec<u16> = rule_text.trim().encode_utf16().collect();
    let (closers, statement_closed) = OpenConstructClosers(&units);
    if closers.is_empty() && !statement_closed && rule_text.trim_start().starts_with('@') {
        // A statement at-rule (@import, @layer a;) ended by EOF.
        units.push(b';' as u16);
    }
    units.extend(closers);
    units
}

/// Whether `text` is a component-value run that stays inside one
/// declaration or prelude when spliced: balanced, with no top-level `;`,
/// `{`, `}` or `!`.
fn IsContainedValue(text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    let source = BlinkString::from_utf16(&units);
    let mut tokenizer = CSSTokenizer::new(StringView::from(&source), 0);
    let mut depth = 0usize;
    loop {
        let token = tokenizer.TokenizeSingleWithComments();
        if token.IsEOF() {
            break;
        }
        match token.GetBlockType() {
            BlockType::kBlockStart => {
                if token.GetType() == CSSParserTokenType::kLeftBraceToken {
                    return false;
                }
                depth += 1;
            }
            BlockType::kBlockEnd => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            BlockType::kNotBlock => {}
        }
        if depth == 0
            && matches!(
                token.GetType(),
                CSSParserTokenType::kSemicolonToken
                    | CSSParserTokenType::kRightBraceToken
                    | CSSParserTokenType::kBadStringToken
                    | CSSParserTokenType::kBadUrlToken
            )
        {
            return false;
        }
        if token.GetType() == CSSParserTokenType::kDelimiterToken && token.Delimiter() == b'!' as u16 {
            return false;
        }
    }
    depth == 0 && OpenConstructClosers(&units).0.is_empty()
}

/// Rebuild the sheet from `units` (StyleSheetContents' new state) with the
/// owner's parser context and link metadata.
fn Rebuild(sheet: &CSSStyleSheet, owner: &ParsedStyleSheet, units: Vec<u16>) -> (CSSStyleSheet, Rc<ParsedStyleSheet>) {
    let replacement = crate::style_sheet_projection::ReparseMutatedStyleSheet(sheet, owner, units);
    let parsed = replacement
        .ParsedBacking::<ParsedStyleSheet>()
        .expect("a reparsed sheet keeps its parsed owner");
    (replacement, parsed)
}

/// The child count of the list at `parent` (the sheet for an empty path).
fn ListCount(contents: &StyleSheetContents, parent: &[u32]) -> Option<usize> {
    if parent.is_empty() {
        return Some(contents.RuleCount());
    }
    RuleAt(contents, parent)?.ChildCount()
}

fn Splice(units: &mut Vec<u16>, start: u32, end: u32, text: &[u16]) -> bool {
    let (start, end) = (start as usize, end as usize);
    if start > end || end > units.len() {
        return false;
    }
    units.splice(start..end, text.iter().copied());
    true
}

/// Replace `start..end` of the sheet source with `text` and rebuild; keep
/// the result only when `accept` holds for the rebuilt contents.
fn SpliceAndRebuild(
    sheet: &CSSStyleSheet,
    owner: &ParsedStyleSheet,
    start: u32,
    end: u32,
    text: &[u16],
    accept: impl FnOnce(&StyleSheetContents) -> bool,
) -> Option<CSSStyleSheet> {
    let mut units = SourceUnits(owner);
    if !Splice(&mut units, start, end, text) {
        return None;
    }
    let (replacement, parsed) = Rebuild(sheet, owner, units);
    accept(&parsed.contents).then_some(replacement)
}

fn Units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Whether a rule list of `chain`'s last rule is a declaration block that
/// also takes rules (CSSParserImpl::ConsumeBlockContents): a style rule,
/// @page, @scope, or a group nested in a style or scope rule.
fn ParsesAsBlockContents(chain: &[CSSOMRule]) -> bool {
    chain.iter().any(|rule| {
        matches!(
            rule.Kind(),
            CSSOMRuleKind::Style | CSSOMRuleKind::Scope | CSSOMRuleKind::Page
        )
    })
}

// css_grouping_rule.cc CalculateNestingContext.
fn NestingContext(chain: &[CSSOMRule]) -> (CSSNestingType, Option<StyleRuleRef>) {
    for rule in chain.iter().rev() {
        let Some(base) = rule.Base() else { continue };
        match base {
            StyleRuleBase::Style(style) => return (CSSNestingType::kNesting, Some(style.clone())),
            StyleRuleBase::Scope(scope) => {
                return (CSSNestingType::kScope, scope.GetStyleScope().RuleForNesting())
            }
            _ => {}
        }
    }
    (CSSNestingType::kNone, None)
}

// style_sheet_contents.cc:278-372 StyleSheetContents::WrapperInsertRule's
// hierarchy checks, without the insertion.
fn TopLevelInsertAllowed(contents: &StyleSheetContents, rule: &StyleRuleBase, index: usize) -> bool {
    let mut pre_count = contents.PreImportLayerStatementRules().len();
    let import_count = contents.ImportRules().len();
    let namespace_count = contents.NamespaceRules().len();
    let child_count = contents.ChildRules().len();
    if pre_count > 0 && import_count == 0 && namespace_count == 0 {
        // The pre-import layer statements become ordinary child rules.
        pre_count = 0;
    }
    let is_statement = matches!(rule, StyleRuleBase::LayerStatement(_));
    if index < pre_count || (index == pre_count && is_statement) {
        return is_statement;
    }
    let mut index = index - pre_count;
    let is_import = matches!(rule, StyleRuleBase::Import(_));
    if index < import_count || (index == import_count && is_import) {
        return is_import;
    }
    if is_import {
        return false;
    }
    index -= import_count;
    let is_namespace = matches!(rule, StyleRuleBase::Namespace(_));
    if index < namespace_count || (index == namespace_count && is_namespace) {
        return is_namespace && child_count == 0;
    }
    !is_namespace
}

/// CSSStyleSheet::insertRule (css_style_sheet.cc) when `parent` is empty,
/// else CSSGroupingRule::insertRule / CSSStyleRule::insertRule
/// (css_grouping_rule.cc ParseRuleForInsert) on the rule at `parent`.
/// `constructed`: the sheet is a constructed CSSStyleSheet.
fn SpliceInsertRule(
    sheet: &CSSStyleSheet,
    parent: &[u32],
    index: usize,
    rule_text: &str,
    constructed: bool,
) -> Result<CSSStyleSheet, CSSOMRuleMutationError> {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let contents = &owner.contents;
    let count = ListCount(contents, parent).ok_or(NotSupported)?;
    if index > count {
        return Err(IndexSize);
    }
    let chain = if parent.is_empty() {
        Vec::new()
    } else {
        RuleChain(contents, parent).ok_or(NotSupported)?
    };
    if chain.last().is_some_and(|rule| rule.Kind() == CSSOMRuleKind::Keyframes) {
        return Err(HierarchyRequest);
    }
    let (nesting, parent_rule) = NestingContext(&chain);
    let mut allowed = kTopLevelRules;
    allowed.Remove(CSSAtRuleID::kCSSAtRuleCharset);
    let mut parse_contents = contents.clone();
    let parsed = CSSParserImpl::ParseRule(
        &Blink(rule_text),
        Some(contents.ParserContext().as_ref()),
        nesting,
        parent_rule,
        Some(&mut parse_contents),
        allowed,
    )
    .ok_or(Syntax)?;
    if parent.is_empty() {
        if parsed.IsImportRule() && constructed {
            return Err(Syntax);
        }
        if !TopLevelInsertAllowed(contents, &parsed, index) {
            return Err(if parsed.IsNamespaceRule() { InvalidState } else { HierarchyRequest });
        }
    } else {
        if parsed.IsNamespaceRule() || parsed.IsImportRule() {
            return Err(HierarchyRequest);
        }
        let nestable = parsed.IsConditionRule()
            || parsed.IsScopeRule()
            || parsed.IsStyleRule()
            || parsed.IsNestedDeclarationsRule()
            || parsed.IsApplyMixinRule()
            || parsed.IsPrivateRule();
        if !nestable && chain.iter().any(|rule| rule.Kind() == CSSOMRuleKind::Style) {
            return Err(HierarchyRequest);
        }
    }

    let units = SourceUnits(&owner);
    let rule_units = ClosedRuleText(rule_text);
    let (offset, text) = if parent.is_empty() {
        if owner.RuleExtents().len() != count {
            return Err(NotSupported);
        }
        match owner.RuleExtents().get(index) {
            Some(extent) => {
                let mut text = rule_units;
                text.push(b'\n' as u16);
                (extent.start, text)
            }
            None => {
                // Appending: close what the last rule left open first.
                let (mut text, statement_closed) = OpenConstructClosers(&units);
                let last_is_statement = owner
                    .RuleExtents()
                    .last()
                    .is_some_and(|extent| extent.end as usize == units.len())
                    && count > 0
                    && matches!(
                        contents.RuleAt(count - 1).as_ref(),
                        StyleRuleBase::Import(_)
                            | StyleRuleBase::Namespace(_)
                            | StyleRuleBase::LayerStatement(_)
                    );
                if !statement_closed && last_is_statement && text.is_empty() {
                    text.push(b';' as u16);
                }
                text.push(b'\n' as u16);
                text.extend(rule_units);
                (units.len() as u32, text)
            }
        }
    } else {
        let (chain, extent) = ExtentAt(&owner, parent).ok_or(NotSupported)?;
        let parent_rule = chain.last().ok_or(NotSupported)?;
        let node = extent.source.clone().ok_or(NotSupported)?;
        let extents = ChildExtents(parent_rule, &extent).ok_or(NotSupported)?;
        let block_contents = ParsesAsBlockContents(&chain);
        let offset: Option<u32> = if index < extents.len() && extents[index].is_some() {
            extents[index].as_ref().map(|extent| extent.start)
        } else if index == extents.len() {
            Some(node.range.body_end)
        } else if index > 0 && extents[index - 1].is_some() {
            extents[index - 1].as_ref().map(|extent| extent.end)
        } else if index == 0
            && !matches!(parent_rule.Kind(), CSSOMRuleKind::Style | CSSOMRuleKind::Scope)
        {
            // (@scope observes its body start before the `{`.)
            Some(node.range.body_start)
        } else {
            None
        };
        let offset = offset.ok_or(NotSupported)?;
        let mut text = Vec::new();
        if block_contents {
            // A declaration before the rule ends here, not in the rule's
            // prelude.
            text.push(b';' as u16);
        }
        text.push(b'\n' as u16);
        text.extend(rule_units);
        text.push(b'\n' as u16);
        (offset, text)
    };
    let parent_path = parent.to_vec();
    SpliceAndRebuild(sheet, &owner, offset, offset, &text, |rebuilt| {
        ListCount(rebuilt, &parent_path) == Some(count + 1)
    })
    .ok_or(Syntax)
}

/// CSSStyleSheet::deleteRule when `parent` is empty, else
/// CSSGroupingRule::deleteRule / CSSStyleRule::deleteRule.
fn SpliceDeleteRule(
    sheet: &CSSStyleSheet,
    parent: &[u32],
    index: usize,
) -> Result<CSSStyleSheet, CSSOMRuleMutationError> {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let contents = &owner.contents;
    let count = ListCount(contents, parent).ok_or(NotSupported)?;
    if index >= count {
        return Err(IndexSize);
    }
    if parent.is_empty() {
        // StyleSheetContents::WrapperDeleteRule refuses a namespace rule
        // while other rules follow it.
        let rule = contents.RuleAt(index);
        if rule.IsNamespaceRule() && !contents.ChildRules().is_empty() {
            return Err(InvalidState);
        }
    }
    let mut path = parent.to_vec();
    path.push(index as u32);
    let (_, extent) = ExtentAt(&owner, &path).ok_or(NotSupported)?;
    let parent_path = parent.to_vec();
    SpliceAndRebuild(sheet, &owner, extent.start, extent.end, &[], |rebuilt| {
        ListCount(rebuilt, &parent_path).is_some_and(|after| after < count)
    })
    .ok_or(NotSupported)
}

/// CSSStyleSheet::replace / replaceSync (css_style_sheet.cc): a constructed
/// sheet's text is parsed without its @import rules (CSSParser::ParseSheet
/// with kDisallowImportRules: StyleSheetContents keeps every other rule,
/// and Blink reports "@import rules are not allowed here"). The second
/// value is whether an @import rule was dropped.
pub fn ParseConstructedStyleSheet(provider: Rc<dyn foundation::url_provider::IURLProvider>, text: &str) -> (CSSStyleSheet, bool) {
    ParseConstructedStyleSheetIn(provider, text, &Default::default())
}

pub fn ParseConstructedStyleSheetIn(
    provider: Rc<dyn foundation::url_provider::IURLProvider>,
    text: &str,
    allocators: &cssom::StyleSheetAllocators,
) -> (CSSStyleSheet, bool) {
    use crate::parsed_style_sheet::{InlineStyleSheetParserContext, ParseWithImportPolicy};
    use crate::parser::css_parser_impl::ParseSheetResult;
    let source = foundation::String::FromUtf8In(text.as_bytes(), &allocators.strings);
    let (parsed, result) = ParseWithImportPolicy(&source, InlineStyleSheetParserContext(provider), false, allocators);
    let dropped = result == ParseSheetResult::kHasUnallowedImportRule;
    let mut sheet = crate::style_sheet_projection::ProjectStyleSheet(&parsed);
    if dropped {
        sheet.AttachParsedBacking(&parsed.source.Utf8(), Rc::new(parsed));
    } else {
        sheet.AttachParsedBacking(text, Rc::new(parsed));
    }
    (sheet, dropped)
}

/// CSSKeyframesRule::appendRule: a keyframe rule that parses is appended;
/// anything else is ignored (Ok(None)).
fn SpliceAppendKeyframe(sheet: &CSSStyleSheet, keyframes: &[u32], rule_text: &str) -> MutationResult {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let (chain, extent) = ExtentAt(&owner, keyframes).ok_or(NotSupported)?;
    let rule = chain.last().ok_or(NotSupported)?;
    let count = rule.ChildCount().ok_or(NotSupported)?;
    if rule.Kind() != CSSOMRuleKind::Keyframes || !IsKeyframeRuleText(rule_text) {
        return Ok(None);
    }
    let node = extent.source.ok_or(NotSupported)?;
    let mut text = Units("\n");
    text.extend(ClosedRuleText(rule_text));
    text.push(b'\n' as u16);
    let path = keyframes.to_vec();
    Ok(SpliceAndRebuild(sheet, &owner, node.range.body_end, node.range.body_end, &text, |rebuilt| {
        RuleAt(rebuilt, &path).and_then(|rule| rule.ChildCount()) == Some(count + 1)
    }))
}

// CSSParser::ParseKeyframeRule's grammar: one qualified rule, a key list
// prelude and a block.
fn IsKeyframeRuleText(rule_text: &str) -> bool {
    let trimmed = rule_text.trim();
    let Some(brace) = trimmed.find('{') else {
        return false;
    };
    IsContainedValue(&trimmed[..brace]) && !trimmed.starts_with('@')
}

/// CSSKeyframesRule::deleteRule: remove the keyframe FindKeyframeIndex
/// selects; an unknown key does nothing.
fn SpliceDeleteKeyframe(sheet: &CSSStyleSheet, keyframes: &[u32], key: &str) -> MutationResult {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let rule = RuleAt(&owner.contents, keyframes).ok_or(NotSupported)?;
    let Some(index) = rule.FindKeyframe(&owner.contents, key) else {
        return Ok(None);
    };
    let mut path = keyframes.to_vec();
    path.push(index as u32);
    let (_, extent) = ExtentAt(&owner, &path).ok_or(NotSupported)?;
    let count = rule.ChildCount().unwrap_or_default();
    let keyframes = keyframes.to_vec();
    Ok(SpliceAndRebuild(sheet, &owner, extent.start, extent.end, &[], |rebuilt| {
        RuleAt(rebuilt, &keyframes).and_then(|rule| rule.ChildCount()) == Some(count.saturating_sub(1))
    }))
}

/// Replace the observed header (prelude) of the rule at `path` with
/// `prelude`; keep the change when the rule is still there, of the same
/// class.
fn ReplacePrelude(sheet: &CSSStyleSheet, path: &[u32], prelude: &str) -> MutationResult {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let (chain, extent) = ExtentAt(&owner, path).ok_or(NotSupported)?;
    let kind = chain.last().ok_or(NotSupported)?.Kind();
    let node = extent.source.ok_or(NotSupported)?;
    let parent = &path[..path.len() - 1];
    let count = ListCount(&owner.contents, parent).ok_or(NotSupported)?;
    // The observed header starts after the at-keyword's whitespace, which an
    // empty prelude (`@media{`) does not have.
    let mut text = Units(" ");
    text.extend(Units(prelude.trim()));
    text.push(b' ' as u16);
    let path = path.to_vec();
    let parent = parent.to_vec();
    Ok(SpliceAndRebuild(sheet, &owner, node.range.header_start, node.range.header_end, &text, |rebuilt| {
        ListCount(rebuilt, &parent) == Some(count)
            && RuleAt(rebuilt, &path).is_some_and(|rule| rule.Kind() == kind)
    }))
}

/// CSSKeyframesRule::setName.
fn SpliceSetKeyframesName(sheet: &CSSStyleSheet, path: &[u32], name: &str) -> MutationResult {
    let owner = Owner(sheet).ok_or(CSSOMRuleMutationError::NotSupported)?;
    let rule = RuleAt(&owner.contents, path).ok_or(CSSOMRuleMutationError::NotSupported)?;
    if rule.Kind() != CSSOMRuleKind::Keyframes {
        return Ok(None);
    }
    // SerializeIdentifier(name) is how cssText writes it; a name that is no
    // <custom-ident> (a CSS-wide keyword) is written as a string.
    match ReplacePrelude(sheet, path, &Identifier(name))? {
        Some(sheet) => Ok(Some(sheet)),
        None => ReplacePrelude(sheet, path, &QuotedString(name)),
    }
}

/// CSSKeyframeRule::setKeyText: SyntaxError for a key list that does not
/// parse.
fn SpliceSetKeyText(sheet: &CSSStyleSheet, path: &[u32], key_text: &str) -> MutationResult {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let keys = CSSParserImpl::ParseKeyframeKeyList(
        Some(owner.contents.ParserContext().as_ref()),
        &Blink(key_text),
    );
    if keys.is_none_or(|keys| keys.is_empty()) || !IsContainedValue(key_text) {
        return Err(Syntax);
    }
    ReplacePrelude(sheet, path, key_text)
}

/// CSSStyleRule::setSelectorText / CSSPageRule::setSelectorText: a selector
/// list that does not parse leaves the rule unchanged.
fn SpliceSetSelectorText(sheet: &CSSStyleSheet, path: &[u32], selector_text: &str) -> MutationResult {
    if !IsContainedValue(selector_text) || selector_text.trim().is_empty() {
        return Ok(None);
    }
    ReplacePrelude(sheet, path, selector_text)
}

/// The rule's MediaQuerySet replaced by `media_text` (MediaList's
/// Owner()->SetMediaQueries): the @media prelude, or the whole @import rule
/// written back with the new media.
fn SetMediaQueriesText(sheet: &CSSStyleSheet, path: &[u32], media_text: &str) -> MutationResult {
    use CSSOMRuleMutationError::*;
    if !media_text.trim().is_empty() && !IsContainedValue(media_text) {
        return Ok(None);
    }
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let (chain, extent) = ExtentAt(&owner, path).ok_or(NotSupported)?;
    let rule = chain.last().ok_or(NotSupported)?;
    match rule {
        CSSOMRule::Rule(base) if rule.Kind() == CSSOMRuleKind::Import => {
            let text = Units(&ImportCssText(base, media_text.trim()));
            let count = owner.contents.RuleCount();
            Ok(SpliceAndRebuild(sheet, &owner, extent.start, extent.end, &text, |rebuilt| {
                rebuilt.RuleCount() == count
            }))
        }
        _ if rule.Kind() == CSSOMRuleKind::Media => ReplacePrelude(sheet, path, media_text),
        _ => Ok(None),
    }
}

/// MediaList::setMediaText.
fn SpliceSetMediaText(sheet: &CSSStyleSheet, path: &[u32], media_text: &str) -> MutationResult {
    SetMediaQueriesText(sheet, path, media_text)
}

/// The queries `medium` parses to (MediaQuerySet::Create), each its
/// CssText.
fn ParseMedium(contents: &StyleSheetContents, medium: &str) -> Vec<String> {
    if medium.is_empty() {
        return Vec::new();
    }
    CSSParserImpl::ParseMediaQuerySetString(Blink(medium), contents.ParserContext())
        .QueryVector()
        .iter()
        .map(|query| Text(query.CssText()))
        .collect()
}

/// MediaList::appendMedium (MediaQuerySet::CopyAndAdd): a medium that is
/// not exactly one query, or one already listed, changes nothing.
fn SpliceAppendMedium(sheet: &CSSStyleSheet, path: &[u32], medium: &str) -> MutationResult {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let rule = RuleAt(&owner.contents, path).ok_or(NotSupported)?;
    let Some(mut queries) = rule.MediaQueries() else {
        return Ok(None);
    };
    let added = ParseMedium(&owner.contents, medium);
    let [query] = added.as_slice() else {
        return Ok(None);
    };
    if queries.contains(query) {
        return Ok(None);
    }
    queries.push(query.clone());
    SetMediaQueriesText(sheet, path, &queries.join(", "))
}

/// MediaList::deleteMedium (MediaQuerySet::CopyAndRemove): NotFoundError
/// when no listed query equals `medium`.
fn SpliceDeleteMedium(sheet: &CSSStyleSheet, path: &[u32], medium: &str) -> MutationResult {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let rule = RuleAt(&owner.contents, path).ok_or(NotSupported)?;
    let Some(queries) = rule.MediaQueries() else {
        return Ok(None);
    };
    let removed = ParseMedium(&owner.contents, medium);
    let [query] = removed.as_slice() else {
        return Ok(None);
    };
    let remaining: Vec<String> = queries.iter().filter(|existing| *existing != query).cloned().collect();
    if remaining.len() == queries.len() {
        return Err(NotFound);
    }
    SetMediaQueriesText(sheet, path, &remaining.join(", "))
}

/// The declaration block of the rule at `path` replaced by `declarations`
/// (its leading declarations for a rule that also holds child rules).
fn SpliceSetDeclarations(sheet: &CSSStyleSheet, path: &[u32], declarations: &str) -> MutationResult {
    use CSSOMRuleMutationError::*;
    let units = Units(declarations);
    if !IsDeclarationBlockText(&units) {
        return Ok(None);
    }
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let (chain, extent) = ExtentAt(&owner, path).ok_or(NotSupported)?;
    let rule = chain.last().ok_or(NotSupported)?;
    let kind = rule.Kind();
    if !kind.HasStyle() || kind == CSSOMRuleKind::NestedDeclarations {
        return Err(NotSupported);
    }
    let node = extent.source.clone().ok_or(NotSupported)?;
    let end = match ChildExtents(rule, &extent) {
        Some(children) if !children.is_empty() => children
            .iter()
            .flatten()
            .next()
            .map_or(node.range.body_end, |child| child.start),
        _ => node.range.body_end,
    };
    let mut text = Units(" ");
    text.extend(units);
    if !declarations.trim_end().ends_with(';') && !declarations.trim().is_empty() {
        text.push(b';' as u16);
    }
    text.push(b' ' as u16);
    let parent = path[..path.len() - 1].to_vec();
    let count = ListCount(&owner.contents, &parent).ok_or(NotSupported)?;
    let path = path.to_vec();
    Ok(SpliceAndRebuild(sheet, &owner, node.range.body_start, end, &text, |rebuilt| {
        ListCount(rebuilt, &parent) == Some(count)
            && RuleAt(rebuilt, &path).is_some_and(|rule| rule.Kind() == kind)
    }))
}

/// A declaration list that stays the rule's own block when spliced:
/// balanced, closed, with no top-level `{` or `}` (nested rules are not
/// declarations: AbstractPropertySetCSSStyleDeclaration::setCSSText parses
/// a declaration list).
fn IsDeclarationBlockText(units: &[u16]) -> bool {
    let source = BlinkString::from_utf16(units);
    let mut tokenizer = CSSTokenizer::new(StringView::from(&source), 0);
    let mut depth = 0usize;
    loop {
        let token = tokenizer.TokenizeSingleWithComments();
        if token.IsEOF() {
            break;
        }
        match token.GetBlockType() {
            BlockType::kBlockStart => {
                if depth == 0 && token.GetType() == CSSParserTokenType::kLeftBraceToken {
                    return false;
                }
                depth += 1;
            }
            BlockType::kBlockEnd => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            BlockType::kNotBlock => {}
        }
    }
    depth == 0 && OpenConstructClosers(units).0.is_empty()
}

/// The rule's declarations with `name` removed, serialized
/// (MutableCSSPropertyValueSet::RemoveProperty, AsText).
fn DeclarationsWithout(rule: &CSSOMRule, name: &str) -> Option<(String, bool)> {
    rule.WithProperties(|set| {
        let mut copy: MutableCSSPropertyValueSet = set.MutableCopy();
        let removed = match PropertyKeyFor(name) {
            Some(PropertyName::Custom(atom)) => copy.RemoveProperty(&atom, None),
            Some(PropertyName::Id(id)) => copy.RemoveProperty(id, None),
            None => false,
        };
        let removed = removed || {
            let index = copy
                .Properties()
                .iter()
                .position(|property| property.Name().RegisteredName().EqualsUtf8(name));
            index.is_some_and(|index| copy.RemovePropertyAtIndex(index as i32, None))
        };
        (Text(copy.AsText()), removed)
    })
}

/// StyleRuleCSSStyleDeclaration::setProperty
/// (AbstractPropertySetCSSStyleDeclaration::setProperty over the rule's
/// set): an unknown property or priority is ignored; an empty value removes
/// the property.
fn SpliceSetProperty(
    sheet: &CSSStyleSheet,
    path: &[u32],
    name: &str,
    value: &str,
    priority: &str,
) -> MutationResult {
    use CSSOMRuleMutationError::*;
    let important = priority.eq_ignore_ascii_case("important");
    if !priority.is_empty() && !important {
        return Ok(None);
    }
    if value.trim().is_empty() {
        return SpliceRemoveProperty(sheet, path, name).map(|(_, sheet)| sheet);
    }
    if PropertyKeyFor(name).is_none() || !IsContainedValue(value) {
        return Ok(None);
    }
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let rule = RuleAt(&owner.contents, path).ok_or(NotSupported)?;
    let (mut declarations, _) = DeclarationsWithout(&rule, name).ok_or(NotSupported)?;
    if !declarations.is_empty() {
        declarations.push(' ');
    }
    declarations.push_str(name);
    declarations.push_str(": ");
    declarations.push_str(value.trim());
    if important {
        declarations.push_str(" !important");
    }
    declarations.push(';');
    SpliceSetDeclarations(sheet, path, &declarations)
}

/// StyleRuleCSSStyleDeclaration::removeProperty: the old value, and the
/// rebuilt sheet when a declaration was removed.
fn SpliceRemoveProperty(
    sheet: &CSSStyleSheet,
    path: &[u32],
    name: &str,
) -> Result<(String, Option<CSSStyleSheet>), CSSOMRuleMutationError> {
    use CSSOMRuleMutationError::*;
    let owner = Owner(sheet).ok_or(NotSupported)?;
    let rule = RuleAt(&owner.contents, path).ok_or(NotSupported)?;
    let old = rule.PropertyValue(name);
    let (declarations, removed) = DeclarationsWithout(&rule, name).ok_or(NotSupported)?;
    if !removed {
        return Ok((old, None));
    }
    Ok((old, SpliceSetDeclarations(sheet, path, &declarations)?))
}

// ---------------------------------------------------------------------------
// In-place rule edits (CSSStyleSheet::WillMutateRules / DidMutateRules).
//
// Blink edits a mutable StyleSheetContents in place: CSSStyleSheet::insertRule
// parses only the new rule (CSSParser::ParseRule), WillMutateRules gives the
// sheet private contents when they are shared (StyleSheetContents::
// CopyOnWrite), StyleSheetContents::WrapperInsertRule inserts it into
// child_rules_, and DidMutateRules only marks the active sheets dirty: the
// RuleSet is rebuilt once, lazily, by the next StyleEngine::UpdateActiveStyle.
//
// Here the first edit after a commit gives the sheet a private copy of its
// contents (one parse of its source) and keeps it on the CSSOM owner
// (`CSSStyleSheet::AttachLiveEdits`, shared by its clones). Each edit then
// changes those contents in place: a top-level insert or delete parses only
// the new rule and calls WrapperInsertRule / WrapperDeleteRule; an edit
// inside a top-level rule (a grouping rule's insertRule, a keyframes
// rule's appendRule, selectorText, MediaList, rule.style, ...) rebuilds only
// that top-level rule from its own source and replaces it. The sheet keeps
// each top-level rule's source beside its rule object, so the next style
// update commits all the edits at once (`MaterializeLiveEdits`, called by
// StyleEngine through Document::CommitCSSOMEdits): one parse of the edited
// source into the sheet's committed owner and one RuleSet rebuild.

/// The live, privately owned contents of a sheet with uncommitted CSSOM rule
/// edits, with the source of each top-level rule in RuleAt order.
pub struct LiveStyleSheet {
    parsed: Rc<ParsedStyleSheet>,
    rule_texts: std::cell::RefCell<Vec<Vec<u16>>>,
}

/// What one rule edit did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CSSOMRuleEdit {
    /// The sheet's rules changed (CSSStyleSheet::DidMutate).
    pub changed: bool,
    /// An @font-face or @import rule was added, changed or removed: its
    /// resources follow the sheet now, so the caller commits the edits at
    /// once (MaterializeLiveEdits) instead of at the next style update.
    pub needs_resources: bool,
}

impl CSSOMRuleEdit {
    fn Unchanged() -> Self {
        Self::default()
    }
}

/// Chromium mutates a sheet containing imports in place (css_style_sheet.cc:
/// 234-249, style_sheet_contents.cc:136-170). Here the live edit owner and
/// its committed projection are separate snapshots. Both are parsed from
/// the exact current rule sequence, so carry the loaded children by rule
/// position, including after a deletion. Never match a new import by URL.
fn RetainLoadedImports(source: &ParsedStyleSheet, snapshot: &ParsedStyleSheet) {
    let from = source.contents.ImportRules();
    if from.is_empty() {
        return;
    }
    let to = snapshot.contents.ImportRules();
    if from.len() != to.len() {
        return;
    }
    for (old, new) in from.iter().zip(to.iter()) {
        if let (StyleRuleBase::Import(old), StyleRuleBase::Import(new)) =
            (old.as_ref(), new.as_ref())
        {
            new.RetainLoadedSheet(old);
        }
    }
}

/// CSSStyleSheet::WillMutateRules: the sheet's private contents, created on
/// the first edit after a commit (StyleSheetContents::CopyOnWrite: the
/// committed contents may be shared by other sheets and StyleEngine's
/// caches, so they are never edited themselves).
fn Live(sheet: &mut CSSStyleSheet) -> Result<Rc<LiveStyleSheet>, CSSOMRuleMutationError> {
    if !CSS_REGISTRY.Contains(CSSModule::CSSOMEditing) {
        return Err(CSSOMRuleMutationError::NotSupported);
    }
    if let Some(live) = sheet.LiveEdits::<LiveStyleSheet>() {
        return Ok(live);
    }
    let owner = Owner(sheet).ok_or(CSSOMRuleMutationError::NotSupported)?;
    let copy = crate::style_sheet_projection::ParseCSSLikeOwner(&owner.source.Utf8(), &owner);
    let parsed = copy
        .ParsedBacking::<ParsedStyleSheet>()
        .ok_or(CSSOMRuleMutationError::NotSupported)?;
    drop(copy);
    RetainLoadedImports(&owner, &parsed);
    if parsed.RuleExtents().len() != parsed.contents.RuleCount() {
        return Err(CSSOMRuleMutationError::NotSupported);
    }
    let units = parsed.source.Span16().unwrap_or_default();
    let rule_texts = parsed
        .RuleExtents()
        .iter()
        .map(|extent| units[extent.start as usize..(extent.end as usize).min(units.len())].to_vec())
        .collect();
    parsed.contents.StartMutation();
    let live = Rc::new(LiveStyleSheet {
        parsed,
        rule_texts: std::cell::RefCell::new(rule_texts),
    });
    sheet.AttachLiveEdits(live.clone());
    Ok(live)
}

/// Whether a rule's source holds an @font-face or @import rule, whose
/// resources follow the sheet's contents.
fn TouchesResources(units: &[u16]) -> bool {
    let text = String::from_utf16_lossy(units).to_ascii_lowercase();
    text.contains("@font-face") || text.contains("@import")
}

/// Replace the top-level rule at `index` of the live contents by `rule`.
fn ReplaceTopLevelRule(
    contents: &Rc<StyleSheetContents>,
    index: usize,
    rule: StyleRuleBaseRef,
) -> Result<(), CSSOMRuleMutationError> {
    let old = contents.RuleAt(index);
    let first_child = contents.PreImportLayerStatementRules().len()
        + contents.ImportRules().len()
        + contents.NamespaceRules().len();
    if index >= first_child
        && contents.ReplaceChildRuleIfExists(&old, rule.clone(), index - first_child) != usize::MAX
    {
        contents.NotifyRuleChanged(old);
        contents.NotifyRuleChanged(rule);
        return Ok(());
    }
    if !contents.WrapperDeleteRule(index) {
        return Err(CSSOMRuleMutationError::NotSupported);
    }
    if !contents.WrapperInsertRule(rule, index) {
        // Restore the rule this edit replaced.
        contents.WrapperInsertRule(old, index);
        return Err(CSSOMRuleMutationError::NotSupported);
    }
    Ok(())
}

/// Apply `edit` to the top-level rule `path[0]` (or a rule inside it): the
/// rule's own source, behind the sheet's @namespace rules, is parsed alone,
/// edited by the source-splicing operation and parsed again, and the result
/// replaces the rule in the live contents. Costs the size of that rule, not
/// of the sheet.
fn EditTopLevelRule(
    sheet: &mut CSSStyleSheet,
    path: &[u32],
    edit: impl FnOnce(&CSSStyleSheet, &[u32]) -> MutationResult,
) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    use CSSOMRuleMutationError::*;
    let live = Live(sheet)?;
    let contents = live.parsed.contents.clone();
    let top = *path.first().ok_or(NotSupported)? as usize;
    if top >= contents.RuleCount() {
        return Err(NotSupported);
    }
    let rule = contents.RuleAt(top);
    // The sheet's @namespace rules give the rule's selectors their prefixes
    // (StyleSheetContents::NamespaceURIFromPrefix). An @import rule stands
    // before them.
    let mut source = Vec::new();
    let mut prefix = 0usize;
    {
        let texts = live.rule_texts.borrow();
        if !rule.IsImportRule() {
            let first = contents.PreImportLayerStatementRules().len() + contents.ImportRules().len();
            for index in first..first + contents.NamespaceRules().len() {
                source.extend_from_slice(&texts[index]);
                source.push(b'\n' as u16);
                prefix += 1;
            }
        }
        source.extend_from_slice(&texts[top]);
    }
    let single = crate::style_sheet_projection::ParseCSSLikeOwner(
        &String::from_utf16_lossy(&source),
        &live.parsed,
    );
    if Owner(&single).is_none_or(|parsed| parsed.contents.RuleCount() != prefix + 1) {
        return Err(NotSupported);
    }
    let mut single_path = path.to_vec();
    single_path[0] = prefix as u32;
    let Some(edited) = edit(&single, &single_path)? else {
        return Ok(CSSOMRuleEdit::Unchanged());
    };
    let parsed = Owner(&edited).ok_or(NotSupported)?;
    if parsed.contents.RuleCount() != prefix + 1 || parsed.RuleExtents().len() != prefix + 1 {
        return Err(NotSupported);
    }
    let extent = &parsed.RuleExtents()[prefix];
    let units = parsed.source.Span16().unwrap_or_default();
    let text = units[extent.start as usize..(extent.end as usize).min(units.len())].to_vec();
    let needs_resources = TouchesResources(&text) || TouchesResources(&live.rule_texts.borrow()[top]);
    ReplaceTopLevelRule(&contents, top, parsed.contents.RuleAt(prefix))?;
    live.rule_texts.borrow_mut()[top] = text;
    Ok(CSSOMRuleEdit {
        changed: true,
        needs_resources,
    })
}

/// CSSStyleSheet::insertRule when `parent` is empty (CSSParser::ParseRule
/// of the new rule only, StyleSheetContents::WrapperInsertRule in place),
/// else CSSGroupingRule::insertRule / CSSStyleRule::insertRule
/// (css_grouping_rule.cc ParseRuleForInsert) on the rule at `parent`.
/// `constructed`: the sheet is a constructed CSSStyleSheet.
pub fn InsertRule(
    sheet: &mut CSSStyleSheet,
    parent: &[u32],
    index: usize,
    rule_text: &str,
    constructed: bool,
) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    use CSSOMRuleMutationError::*;
    if !parent.is_empty() {
        return EditTopLevelRule(sheet, parent, |single, parent| {
            SpliceInsertRule(single, parent, index, rule_text, false).map(Some)
        });
    }
    let live = Live(sheet)?;
    let contents = live.parsed.contents.clone();
    if index > contents.RuleCount() {
        return Err(IndexSize);
    }
    let mut allowed = kTopLevelRules;
    allowed.Remove(CSSAtRuleID::kCSSAtRuleCharset);
    let mut parse_contents = contents.clone();
    let parsed = CSSParserImpl::ParseRule(
        &Blink(rule_text),
        Some(contents.ParserContext().as_ref()),
        CSSNestingType::kNone,
        None,
        Some(&mut parse_contents),
        allowed,
    )
    .ok_or(Syntax)?;
    if parsed.IsImportRule() && constructed {
        return Err(Syntax);
    }
    if !TopLevelInsertAllowed(&contents, &parsed, index) {
        return Err(if parsed.IsNamespaceRule() { InvalidState } else { HierarchyRequest });
    }
    let needs_resources = parsed.IsImportRule() || parsed.IsFontFaceRule() || TouchesResources(&Units(rule_text));
    if !contents.WrapperInsertRule(parsed, index) {
        return Err(HierarchyRequest);
    }
    live.rule_texts.borrow_mut().insert(index, ClosedRuleText(rule_text));
    Ok(CSSOMRuleEdit {
        changed: true,
        needs_resources,
    })
}

/// CSSStyleSheet::deleteRule when `parent` is empty
/// (StyleSheetContents::WrapperDeleteRule in place), else
/// CSSGroupingRule::deleteRule / CSSStyleRule::deleteRule.
pub fn DeleteRule(
    sheet: &mut CSSStyleSheet,
    parent: &[u32],
    index: usize,
) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    use CSSOMRuleMutationError::*;
    if !parent.is_empty() {
        return EditTopLevelRule(sheet, parent, |single, parent| {
            SpliceDeleteRule(single, parent, index).map(Some)
        });
    }
    let live = Live(sheet)?;
    let contents = live.parsed.contents.clone();
    if index >= contents.RuleCount() {
        return Err(IndexSize);
    }
    let rule = contents.RuleAt(index);
    if rule.IsNamespaceRule() && !contents.ChildRules().is_empty() {
        return Err(InvalidState);
    }
    let needs_resources = rule.IsImportRule()
        || rule.IsFontFaceRule()
        || TouchesResources(&live.rule_texts.borrow()[index]);
    if !contents.WrapperDeleteRule(index) {
        return Err(InvalidState);
    }
    live.rule_texts.borrow_mut().remove(index);
    Ok(CSSOMRuleEdit {
        changed: true,
        needs_resources,
    })
}

/// CSSKeyframesRule::appendRule.
pub fn AppendKeyframe(sheet: &mut CSSStyleSheet, keyframes: &[u32], rule_text: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    if !CSS_REGISTRY.Contains(CSSModule::Animations) {
        return Err(CSSOMRuleMutationError::InvalidState);
    }
    EditTopLevelRule(sheet, keyframes, |single, path| SpliceAppendKeyframe(single, path, rule_text))
}

/// CSSKeyframesRule::deleteRule.
pub fn DeleteKeyframe(sheet: &mut CSSStyleSheet, keyframes: &[u32], key: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    if !CSS_REGISTRY.Contains(CSSModule::Animations) {
        return Err(CSSOMRuleMutationError::InvalidState);
    }
    EditTopLevelRule(sheet, keyframes, |single, path| SpliceDeleteKeyframe(single, path, key))
}

/// CSSKeyframesRule::setName.
pub fn SetKeyframesName(sheet: &mut CSSStyleSheet, path: &[u32], name: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    if !CSS_REGISTRY.Contains(CSSModule::Animations) {
        return Err(CSSOMRuleMutationError::InvalidState);
    }
    EditTopLevelRule(sheet, path, |single, path| SpliceSetKeyframesName(single, path, name))
}

/// CSSKeyframeRule::setKeyText.
pub fn SetKeyText(sheet: &mut CSSStyleSheet, path: &[u32], key_text: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    if !CSS_REGISTRY.Contains(CSSModule::Animations) {
        return Err(CSSOMRuleMutationError::InvalidState);
    }
    EditTopLevelRule(sheet, path, |single, path| SpliceSetKeyText(single, path, key_text))
}

/// CSSStyleRule::setSelectorText / CSSPageRule::setSelectorText.
pub fn SetSelectorText(sheet: &mut CSSStyleSheet, path: &[u32], selector_text: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    EditTopLevelRule(sheet, path, |single, path| SpliceSetSelectorText(single, path, selector_text))
}

/// MediaList::setMediaText.
pub fn SetMediaText(sheet: &mut CSSStyleSheet, path: &[u32], media_text: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    EditTopLevelRule(sheet, path, |single, path| SpliceSetMediaText(single, path, media_text))
}

/// MediaList::appendMedium.
pub fn AppendMedium(sheet: &mut CSSStyleSheet, path: &[u32], medium: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    EditTopLevelRule(sheet, path, |single, path| SpliceAppendMedium(single, path, medium))
}

/// MediaList::deleteMedium.
pub fn DeleteMedium(sheet: &mut CSSStyleSheet, path: &[u32], medium: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    EditTopLevelRule(sheet, path, |single, path| SpliceDeleteMedium(single, path, medium))
}

/// AbstractPropertySetCSSStyleDeclaration::setCSSText on a rule's style.
pub fn SetDeclarations(sheet: &mut CSSStyleSheet, path: &[u32], declarations: &str) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    EditTopLevelRule(sheet, path, |single, path| SpliceSetDeclarations(single, path, declarations))
}

/// StyleRuleCSSStyleDeclaration::setProperty.
pub fn SetProperty(
    sheet: &mut CSSStyleSheet,
    path: &[u32],
    name: &str,
    value: &str,
    priority: &str,
) -> Result<CSSOMRuleEdit, CSSOMRuleMutationError> {
    EditTopLevelRule(sheet, path, |single, path| SpliceSetProperty(single, path, name, value, priority))
}

/// StyleRuleCSSStyleDeclaration::removeProperty: the old value.
pub fn RemoveProperty(
    sheet: &mut CSSStyleSheet,
    path: &[u32],
    name: &str,
) -> Result<(String, CSSOMRuleEdit), CSSOMRuleMutationError> {
    let old = SheetContents(sheet, &[])
        .and_then(|contents| RuleAt(&contents, path))
        .map(|rule| rule.PropertyValue(name))
        .unwrap_or_default();
    let edit = EditTopLevelRule(sheet, path, |single, path| {
        SpliceRemoveProperty(single, path, name).map(|(_, edited)| edited)
    })?;
    Ok((old, edit))
}

/// The committed form of a sheet with live rule edits: its rules' source
/// parsed once into a new owner (StyleSheetContents and its CSSOM
/// projection), keeping the sheet's owner metadata. `None` without edits.
pub fn MaterializeLiveEdits(sheet: &CSSStyleSheet) -> Option<CSSStyleSheet> {
    let live = sheet.LiveEdits::<LiveStyleSheet>()?;
    let texts = live.rule_texts.borrow();
    let mut units = Vec::with_capacity(texts.iter().map(|text| text.len() + 1).sum());
    for text in texts.iter() {
        units.extend_from_slice(text);
        units.push(b'\n' as u16);
    }
    let mut committed =
        crate::style_sheet_projection::ReparseMutatedStyleSheet(sheet, &live.parsed, units);
    if let Some(snapshot) = Owner(&committed) {
        RetainLoadedImports(&live.parsed, &snapshot);
    }
    committed.loading = sheet.loading;
    Some(committed)
}