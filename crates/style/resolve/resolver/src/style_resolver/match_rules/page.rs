/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 2004-2005 Allan Sandfeld Jensen (kde@carewolf.com)
 * Copyright (C) 2006, 2007 Nicholas Shanks (webkit@nickshanks.com)
 * Copyright (C) 2005, 2006, 2007, 2008, 2009, 2010, 2011, 2012, 2013 Apple Inc.
 * All rights reserved.
 * Copyright (C) 2007 Alexey Proskuryakov <ap@webkit.org>
 * Copyright (C) 2007, 2008 Eric Seidel <eric@webkit.org>
 * Copyright (C) 2008, 2009 Torch Mobile Inc. All rights reserved.
 * (http://www.torchmobile.com/)
 * Copyright (c) 2011, Code Aurora Forum. All rights reserved.
 * Copyright (C) Research In Motion Limited 2011. All rights reserved.
 * Copyright (C) 2012 Google Inc. All rights reserved.
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 */

// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// core/css/page_rule_collector.cc:44-184 and
// core/css/resolver/style_resolver.cc:2182-2270.
use super::*;
use layout_style::style::page_style::PageMarginSlot;
use style_model::css_selector::{MatchType, PseudoType};
use style_model::valid_property_filter::ValidPropertyFilter;
use style_sheets::css_at_rule_id::CSSAtRuleID;
use style_sheets::style_rule::{StyleRuleBase, StyleRulePage};

// Blink style_resolver.cc:2272-2301. Keep parser identifiers in Style.
pub fn PageMarginSlotFor(id: CSSAtRuleID) -> Option<PageMarginSlot> {
    use CSSAtRuleID::*;
    use PageMarginSlot::*;
    Some(match id {
        kCSSAtRuleTopLeft => TopLeft,
        kCSSAtRuleTopCenter => TopCenter,
        kCSSAtRuleTopRight => TopRight,
        kCSSAtRuleRightTop => RightTop,
        kCSSAtRuleRightMiddle => RightMiddle,
        kCSSAtRuleRightBottom => RightBottom,
        kCSSAtRuleBottomLeft => BottomLeft,
        kCSSAtRuleBottomCenter => BottomCenter,
        kCSSAtRuleBottomRight => BottomRight,
        kCSSAtRuleLeftTop => LeftTop,
        kCSSAtRuleLeftMiddle => LeftMiddle,
        kCSSAtRuleLeftBottom => LeftBottom,
        kCSSAtRuleTopLeftCorner => TopLeftCorner,
        kCSSAtRuleTopRightCorner => TopRightCorner,
        kCSSAtRuleBottomRightCorner => BottomRightCorner,
        kCSSAtRuleBottomLeftCorner => BottomLeftCorner,
        _ => return None,
    })
}

/// The request belongs to the current print pass. The stylesheet owners
/// stay in Style. An embedder can select a different computed page style.
pub struct PageStyleRequest<'a> {
    pub index: usize,
    pub name: &'a AtomicString,
    pub margin: Option<PageMarginSlot>,
    inputs: StyleCascadeInputs<'a>,
    ua: &'a RuleSet,
    author: Option<Rc<ScopedRuleCollection>>,
}

impl<'a> PageStyleRequest<'a> {
    pub fn new(
        index: usize,
        name: &'a AtomicString,
        inputs: StyleCascadeInputs<'a>,
        ua: &'a ActiveStyleSheetRuleSet,
        author: &Rc<Vec<ActiveStyleSheetRuleSet>>,
        cache: Option<&Rc<ScopedRuleCollectionCache>>,
    ) -> Self {
        let root = inputs
            .document
            .expect("page style requires a document")
            .Root().index;
        Self {
            index,
            name,
            margin: None,
            inputs,
            ua: &ua.rule_set,
            author: ScopedRules(cache, author, root, root),
        }
    }

    pub fn ParentStyle(&self) -> &ComputedStyle {
        StyleRef(
            self.inputs
                .parent
                .as_ref()
                .expect("page context inherits the root"),
        )
    }

    pub(crate) fn Resolve(
        mut self,
        cascade: &dyn IStyleCascadeEngine,
    ) -> Result<ComputedStyleHandle, Vec<CascadeFallback>> {
        let _trace = browser_tracing::span("style_resolve", "StyleResolver.StyleForPage");
        let mut builder = ComputedStyleBuilder::from_initial_and_parent(
            StyleRef(&self.inputs.base),
            self.ParentStyle(),
            IsAtShadowBoundary::kNotAtShadowBoundary,
        );
        builder.SetDisplay(EDisplay::kBlock);
        builder.SetIsPageMarginBox(self.margin.is_some());
        let collector = PageRuleCollector {
            margin: self.margin,
            name: self.name,
            first: self.index == 0,
            left: (self.index % 2 == 1) ^ !self.ParentStyle().IsLeftToRightDirection(),
        };
        let result = &mut self.inputs.match_result;
        collector.MatchPageRules(self.ua, CascadeOrigin::kUserAgent, None, result);
        if let Some(author) = self.author {
            let layers = author.resolver.GetCascadeLayerMap().map(Rc::as_ref);
            for sheet in &author.inputs {
                collector.MatchPageRules(&sheet.rule_set, CascadeOrigin::kAuthor, layers, result);
            }
        }
        if result.HasMatchedProperties() {
            crate::style_cascade::ApplyLentMatchResultWithFilter(
                cascade,
                self.inputs,
                CascadeFilter::new(),
                &mut builder,
            )
            .0?;
        }
        Ok(TakeBuilderStyle(builder))
    }
}

struct PageRuleCollector<'a> {
    margin: Option<PageMarginSlot>,
    name: &'a AtomicString,
    first: bool,
    left: bool,
}

impl PageRuleCollector<'_> {
    fn Matches(&self, page: &StyleRulePage) -> bool {
        page.SelectorList()
            .ComplexAt(0)
            .SimpleSelectors()
            .all(|component| {
                if component.Match() == MatchType::kTag {
                    return component.TagQName().LocalName() == self.name;
                }
                match component.GetPseudoType() {
                    PseudoType::kPseudoFirstPage => self.first,
                    PseudoType::kPseudoLeftPage => self.left,
                    PseudoType::kPseudoRightPage => !self.left,
                    _ => true,
                }
            })
    }

    // PageRuleCollector::MatchPageRules sorts within each RuleSet. This
    // pass consumes only page declarations. Margin boxes have their own pass.
    fn MatchPageRules(
        &self,
        rules: &RuleSet,
        origin: CascadeOrigin,
        layers: Option<&CascadeLayerMap>,
        result: &mut MatchResult,
    ) {
        let mut matched = rules
            .PageRules()
            .iter()
            .filter(|rule| {
                self.Matches(&rule.value)
                    && if self.margin.is_some() {
                        !rule.value.ChildRules().is_empty()
                    } else {
                        rule.value
                            .Properties()
                            .WithPropertySet(|set| !set.IsEmpty())
                    }
            })
            .collect::<Vec<_>>();
        if matched.is_empty() {
            return;
        }
        matched.sort_by_key(|rule| {
            let order = layers
                .zip(rule.layer.as_ref())
                .map_or(u16::MAX, |(map, layer)| map.GetLayerOrder(layer));
            (order, rule.value.SelectorList().ComplexAt(0).Specificity())
        });
        if origin == CascadeOrigin::kAuthor {
            result.BeginAddingAuthorRulesForTreeScope(Rc::new(crate::style_cascade::DocumentScope));
        }
        let mut data = MatchedPropertiesData::default();
        data.origin = origin;
        data.set_valid_property_filter(ValidPropertyFilter::kPageContext as u8);
        for rule in matched {
            if let Some(slot) = self.margin {
                for child in rule.value.ChildRules() {
                    if let StyleRuleBase::PageMargin(margin) = child.as_ref() {
                        if PageMarginSlotFor(margin.ID()) == Some(slot) {
                            result.AddMatchedProperties(margin.SharedProperties(), None, data);
                        }
                    }
                }
            } else {
                result.AddMatchedProperties(rule.value.SharedProperties(), None, data);
            }
        }
    }
}
