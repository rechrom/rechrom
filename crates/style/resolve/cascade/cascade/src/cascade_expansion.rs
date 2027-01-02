// Copyright 2020 The Chromium Authors. All rights reserved.
// BSD-style license; see the LICENSE file.
// cpp: third_party/blink/renderer/core/css/resolver/cascade_expansion.h
// cpp: third_party/blink/renderer/core/css/resolver/cascade_expansion.cc
// cpp: third_party/blink/renderer/core/css/resolver/cascade_expansion-inl.h
// Source ledger (physical/effective/mapped/omitted/pending):
//   cascade_expansion.h:      88 / 27 / 13 / 14 / 0
//   cascade_expansion.cc:     75 / 58 / 51 /  7 / 0
//   cascade_expansion-inl.h:  84 / 64 / 55 /  9 / 0
//   total:                  247 /149 /119 / 30 / 0
// Effective removes comments/blank lines but retains source delimiters,
// declarations and preprocessing; mapped + omitted + pending = effective.
// Production h:22-30,79-84, cc:14-52,56-73 and inl:18-80 are fully mapped.
// Omitted h:5-6,8-15,17,19,86,88; cc:5,7-8,10,12,54,75;
// inl:5-6,10,12-14,16,82,84: preprocessing/includes, namespace and forward
// declaration boilerplate only. No production source remains pending.
// Expansion preserves original logical/surrogate property IDs; conversion
// to physical properties remains in StyleCascade::ResolveSurrogate, as in C++.
// Declarations are read from the matched CSSPropertyValueSet in place; no
// alternate declaration/key model is built.
#![allow(non_snake_case, non_upper_case_globals)]
use super::cascade_filter::CascadeFilter;
use super::cascade_priority::CascadePriority;
use super::style_resolver_state::WithUtf8Name;
use super::match_result::MatchedProperties;
use style_parser::css_property_value::IsAffectedByAll;
use style_parser::css_property_value_set::CSSPropertyValueSetRuleHandle;
use style_sheets::property_registry::PropertyRegistry;
use crate::css_property_name::CSSPropertyName;
use crate::properties::css_property::CSSProperty;
use crate::valid_property_filter::ValidPropertyFilter;
use foundation::{AtomicString};
use style_values::{kIntFirstCSSProperty, kIntLastCSSProperty, CSSPropertyID, ConvertToCSSPropertyID};

// cpp: custom_property.cc:30-37 CustomProperty(name, document): a custom
// property is inherited unless its @property registration says otherwise.
pub fn CustomPropertyMetadata(
    name: &AtomicString,
    registry: Option<&PropertyRegistry>,
) -> CSSProperty {
    // PropertyRegistry::Registration is a map lookup on the AtomicString;
    // with no @property / registerProperty registration (the common case)
    // nothing can match, so skip the UTF-8 key conversion per declaration.
    let inherited = registry
        .filter(|registry| !registry.IsEmpty())
        // custom_property.cc:39-42. The key is borrowed for Registration.
        .and_then(|registry| WithUtf8Name(name, |key| registry.Registration(key)))
        .map_or(true, |registration| registration.Inherits());
    CSSProperty::new(
        CSSPropertyID::kVariable,
        CSSProperty::kProperty
            | CSSProperty::kLonghand
            | if inherited { CSSProperty::kInherited } else { 0 }
            | CSSProperty::kNotVisited
            | CSSProperty::kNotAnimation
            | CSSProperty::kNotLegacyOverlapping,
        ' ',
    )
}
// cpp: cascade_expansion.h:26-29.
pub const kMaxDeclarationIndex: usize = u16::MAX as usize;
pub const kMaxMatchedPropertiesIndex: usize = u16::MAX as usize;
// cpp: cascade_expansion.cc:14-37.
fn AddValidPropertiesFilter(filter: CascadeFilter, matched: &MatchedProperties) -> CascadeFilter {
    let flag = match matched.data_.valid_property_filter() {
        x if x == ValidPropertyFilter::kNoFilter as u8 => return filter,
        x if x == ValidPropertyFilter::kCue as u8 => CSSProperty::kValidForCue,
        x if x == ValidPropertyFilter::kFirstLetter as u8 => CSSProperty::kValidForFirstLetter,
        x if x == ValidPropertyFilter::kFirstLine as u8 => CSSProperty::kValidForFirstLine,
        x if x == ValidPropertyFilter::kMarker as u8 => CSSProperty::kValidForMarker,
        x if x == ValidPropertyFilter::kHighlightLegacy as u8 => {
            CSSProperty::kValidForHighlightLegacy
        }
        x if x == ValidPropertyFilter::kHighlight as u8 => CSSProperty::kValidForHighlight,
        x if x == ValidPropertyFilter::kPositionTry as u8 => CSSProperty::kValidForPositionTry,
        x if x == ValidPropertyFilter::kPageContext as u8 => CSSProperty::kValidForPageContext,
        _ => unreachable!("source valid-property filter must be enum member"),
    };
    filter.Add(flag)
}
// cpp: cascade_expansion.cc:39-51. CSSSelector source bit values are
// kMatchLink=1,kMatchVisited=2,kMatchAll=3, as existing MatchResult stores.
fn AddLinkFilter(filter: CascadeFilter, matched: &MatchedProperties) -> CascadeFilter {
    match matched.data_.link_match_type() {
        2 => filter.Add(CSSProperty::kVisited),
        1 => filter.Add(CSSProperty::kNotVisited),
        3 => filter,
        _ => filter
            .Add(CSSProperty::kVisited)
            .Add(CSSProperty::kNotVisited),
    }
}
// cpp: cascade_expansion.cc:55-61.
pub fn CreateExpansionFilter(matched: &MatchedProperties) -> CascadeFilter {
    AddLinkFilter(
        AddValidPropertiesFilter(CascadeFilter::new(), matched),
        matched,
    )
}
// cpp: cascade_expansion.cc:63-73.
pub fn IsInAllExpansion(id: CSSPropertyID) -> bool {
    if !style_model::css_registry::CSS_REGISTRY.HasCanonical(id) {
        return false;
    }
    let property = CSSProperty::Get(id);
    !property.IsShorthand()
        && (IsAffectedByAll(property.PropertyID())
            || property
                .GetUnvisitedProperty()
                .is_some_and(|unvisited| IsAffectedByAll(unvisited.PropertyID())))
}
// cpp: cascade_expansion.h:79-84; cascade_expansion-inl.h:18-80.
// The declarations are read in place from the matched CSSPropertyValueSet.
pub fn ExpandCascade(
    matched: &MatchedProperties,
    index: usize,
    registry: Option<&PropertyRegistry>,
    mut output: impl FnMut(CascadePriority, CSSPropertyName),
) {
    let Some(set) = matched
        .properties
        .AsAny()
        .downcast_ref::<CSSPropertyValueSetRuleHandle>()
    else {
        return;
    };
    set.WithPropertySet(|set| {
        let properties = set.Properties();
        if properties.len() > kMaxDeclarationIndex + 1 || index > kMaxMatchedPropertiesIndex {
            return;
        }
        let filter = CreateExpansionFilter(matched);
        let expand_visited = !filter.Requires(CSSProperty::kNotVisited);
        for (declaration, reference) in properties.iter().enumerate() {
            let id = reference.PropertyID();
            let data = &matched.data_;
            let priority = CascadePriority::FromParts(
                data.origin,
                reference.IsImportant(),
                data.tree_order,
                data.is_inline_style(),
                data.is_try_style(),
                data.is_try_tactics_style,
                data.layer_order,
                index as u16,
                declaration as u16,
            );
            if id == CSSPropertyID::kVariable {
                let property = CustomPropertyMetadata(reference.CustomPropertyName(), registry);
                if filter.Accepts(&property) {
                    output(
                        priority,
                        CSSPropertyName::custom(reference.CustomPropertyName().clone()),
                    );
                }
            } else if id == CSSPropertyID::kAll {
                for i in kIntFirstCSSProperty..=kIntLastCSSProperty {
                    let expanded = ConvertToCSSPropertyID(i);
                    if !IsInAllExpansion(expanded) {
                        continue;
                    }
                    if filter.Accepts(CSSProperty::Get(expanded)) {
                        output(priority, CSSPropertyName::new(expanded));
                    }
                }
            } else {
                let property = CSSProperty::Get(id);
                if filter.Accepts(property) {
                    output(priority, CSSPropertyName::new(id));
                }
                if expand_visited {
                    if let Some(visited) = property.GetVisitedProperty() {
                        if filter.Accepts(visited) {
                            output(priority, CSSPropertyName::new(visited.PropertyID()));
                        }
                    }
                }
            }
        }
    });
}
