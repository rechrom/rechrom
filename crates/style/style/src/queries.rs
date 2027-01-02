//! The Style engine's read door (`StyleEngine::Query`) and the values it
//! returns.

/// getComputedStyle's read over an element's ComputedStyle owner
/// (core/css/css_computed_style_declaration.cc), with the layout-object
/// facts its layout-dependent properties read.
pub use crate::css_computed_style_declaration::{
    CSSComputedStyleDeclaration, ComputedStyleLayoutObject, ComputedStyleValueOptions,
    LayoutObjectFacts,
};
pub use layout_style::style::{
    computed_grid_track_list::UsedGridTracks, grid_enums::GridTrackSizingDirection,
};
pub use crate::CSSInlineDeclarationMutation;
pub use crate::document_style_engine::IStyleEngine;
pub use crate::cssom_execution_context::DocumentCSSOMSource;
pub use crate::property_registry::PropertyRegistry;
pub use crate::document_style_engine::{CustomPropertyMemoryDiagnostics, StyleQueries, StyleQuery};

/// The parser and CDP both count UTF-16 code units. Nested rules need
/// separate ranges for the declaration and child blocks.
#[cfg(feature = "inspector")]
pub fn InspectorRuleSource(
    sheet: &cssom::CSSStyleSheet,
    i: usize,
) -> Option<(u64, [u32; 4], String)> {
    let parsed = sheet.ParsedBacking::<crate::parsed_style_sheet::ParsedStyleSheet>()?;
    let source = parsed.RuleExtents().get(i)?.source.as_ref()?;
    if !source.children.is_empty() || sheet.HasLiveEdits() {
        return None;
    }
    let range = &source.range;
    let units = parsed.source.Span16()?;
    let start = range.body_start as usize;
    let end = range.body_end as usize;
    let text = String::from_utf16_lossy(units.get(start..end)?);
    let position = |offset: usize| {
        let prefix = &units[..offset];
        let line = prefix.iter().filter(|c| **c == 10).count() as u32;
        let column = prefix.iter().rev().take_while(|c| **c != 10).count() as u32;
        (line, column)
    };
    let (a, b) = position(start);
    let (c, d) = position(end);
    Some((sheet.Identity(), [a, b, c, d], text))
}

/// MediaQuerySet::Create (core/css/media_list.cc:60-74). Window keeps
/// the parsed list for re-evaluation as the frame's media values change.
pub use crate::media_queries::media_query_evaluator::MediaQuerySetValue as MediaQuerySet;
pub use crate::parser::media_query_parser::ParseMediaQuerySet;

/// Stateless CSS grammar reads shared by FontFaceSet and Web Animations.
pub use crate::{ParseEasingFunction, ParseFontForMatching, ParsedEasingFunction};
pub use crate::css_value_keywords::CSSValueID;

/// Inspector reads follow the registered CSS longhands of this build.
#[cfg(feature = "inspector")]
pub fn InspectorLonghands() -> impl Iterator<Item = &'static str> {
    use crate::css_property_names::{CSSPropertyIDList, RegisteredPropertyName};
    use crate::properties::css_property::CSSProperty;
    CSSPropertyIDList.into_iter().filter_map(|id| {
        let name = RegisteredPropertyName(id)?;
        let property = CSSProperty::Get(id);
        (property.IsLonghand() && !property.IsInternal() && !property.IsVisited()).then_some(name)
    })
}

#[cfg(feature = "inspector")]
pub fn InspectorDeclarationIndex(
    sheet: &cssom::CSSStyleSheet,
    range: [u32; 4],
) -> Result<usize, &'static str> {
    let contents = crate::cssom_rules::SheetContents(sheet, &[]).ok_or("Sheet not loaded")?;
    (0..contents.RuleCount())
        .find(|&i| {
            matches!(contents.RuleAt(i).as_ref(), crate::style_rule::StyleRuleBase::Style(_))
                && InspectorRuleSource(sheet, i).is_some_and(|(_, r, _)| r == range)
        })
        .ok_or("Stale or unsupported declaration range")
}

#[cfg(feature = "inspector")]
pub fn InspectorDeclarations(
    sheet: &cssom::CSSStyleSheet,
    index: usize,
) -> Result<Vec<cssom::CSSDeclaration>, &'static str> {
    let contents = crate::cssom_rules::SheetContents(sheet, &[]).ok_or("Sheet not loaded")?;
    if index >= contents.RuleCount() {
        return Err("Rule removed");
    }
    let rule = contents.RuleAt(index);
    let crate::style_rule::StyleRuleBase::Style(rule) = rule.as_ref() else {
        return Err("Missing style rule");
    };
    Ok(crate::style_sheet_projection::ProjectDeclarations(&rule.Properties()))
}

#[cfg(feature = "inspector")]
pub fn InspectorInlineDeclarations(tree: &style_contracts::style_document::StyleDocument, index: usize) -> Vec<cssom::CSSDeclaration> {
    use crate::parser::css_parser_mode::CSSParserMode;
    use crate::style_sheet_projection::{ProjectDeclarations, ResolveInlineStyle};
    use style_contracts::style_document::IStyleDocument;
    let element = tree.Query(index).node;
    let mode = if element.Namespace() == style_contracts::DOMNamespace::kHTML
        && tree.Query(tree.Root()).DocumentInfo().mode != style_contracts::values::CompatibilityMode::kQuirks
    {
        CSSParserMode::kHTMLStandardMode
    } else {
        CSSParserMode::kHTMLQuirksMode
    };
    let inline = ResolveInlineStyle(&element.InlineStyle(), mode);
    ProjectDeclarations(&inline.Declarations())
}

fn FontFamilyValue(name: &foundation::AtomicString) -> crate::css_values::CSSFontFamilyValue {
    crate::css_values::CSSFontFamilyValue(foundation::String::from_utf16(
        name.utf16_units().unwrap_or_default(),
    ))
}

/// FontFace::SetFontFamilyNeedsQuoting (core/css/font_face.cc:554-557).
pub fn FontFamilyNeedsQuoting(name: &foundation::AtomicString) -> bool {
    FontFamilyValue(name).FontFamilyNeedsQuoting()
}

/// FontFace::family uses the same CSSOM serialization as CSSFontFamilyValue
/// (core/css/font_face.cc:293-296, core/css/css_markup.cc:225-232).
pub fn SerializeFontFamily(name: &foundation::AtomicString) -> foundation::String {
    use crate::css_value::CSSValueSubclass;
    FontFamilyValue(name).CustomCSSText()
}
