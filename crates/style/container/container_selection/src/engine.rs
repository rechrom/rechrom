// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Blink ContainerSelector and eligibility for a single flat-tree candidate.
use foundation::{AtomicString, IsHorizontalWritingMode};
use layout_style::style::{computed_style::ComputedStyle, computed_style_constants::PseudoId};
use style_model::kleene_value::KleeneValue;
use style_parser::css_values::{CSSUnparsedDeclarationValue, Value};
use style_sheets::media_queries::{
    conditional_exp_node::ConditionalExpNodeVisitor, media_query_exp::MediaQueryExp,
};
use style_sheets::style_rule::ContainerQuery;

pub struct ContainerSelectionContext<'a> {
    pub element: style_contracts::Element,
    pub style: &'a ComputedStyle,
    /// None means the recalc walk is looking for its nearest size container.
    pub selector: Option<&'a ContainerSelector>,
}

pub trait IContainerSelectionEngine {
    fn Matches(&self, candidate: &ContainerSelectionContext<'_>) -> bool;
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

#[derive(Default)]
pub struct ContainerSelectionEngine;
impl IContainerSelectionEngine for ContainerSelectionEngine {
    fn Matches(&self, candidate: &ContainerSelectionContext<'_>) -> bool {
        let style = candidate.style;
        match candidate.selector {
            Some(selector) => selector.Matches(style),
            None => style.StyleType() == PseudoId::kPseudoIdNone && style.ContainerType() & 3 != 0,
        }
    }
}

const FEATURE_UNKNOWN: u16 = 1 << 1;
const FEATURE_WIDTH: u16 = 1 << 2;
const FEATURE_HEIGHT: u16 = 1 << 3;
const FEATURE_INLINE_SIZE: u16 = 1 << 4;
const FEATURE_BLOCK_SIZE: u16 = 1 << 5;
const FEATURE_STYLE: u16 = 1 << 6;
const FEATURE_STICKY: u16 = 1 << 7;
const FEATURE_SNAP: u16 = 1 << 8;
const FEATURE_SCROLLABLE: u16 = 1 << 9;
const FEATURE_SCROLLED: u16 = 1 << 10;
const FEATURE_ANCHORED: u16 = 1 << 11;

/// Typed ownership translation of Blink's `ContainerSelector`. Keeping the
/// query beside the name preserves feature axes which cannot be reconstructed
/// from a name-only projection.
#[derive(Clone)]
pub struct ContainerSelector {
    name: AtomicString,
    flags: u16,
}

impl ContainerSelector {
    // cpp: css_to_length_conversion_data.cc:49-61
    // Container-relative units select independently for each physical axis.
    pub fn ForPhysicalAxis(horizontal: bool) -> Self {
        Self {
            name: AtomicString::default(),
            flags: if horizontal {
                FEATURE_WIDTH
            } else {
                FEATURE_HEIGHT
            },
        }
    }

    pub fn FromQuery(query: &ContainerQuery) -> Self {
        struct FeatureCollector(u16);
        impl ConditionalExpNodeVisitor<Value, CSSUnparsedDeclarationValue> for FeatureCollector {
            fn EvaluateMediaQueryFeatureExpNode(
                &mut self,
                exp: &MediaQueryExp<Value, CSSUnparsedDeclarationValue>,
            ) -> KleeneValue {
                if exp.HasStyleRange() {
                    self.0 |= FEATURE_STYLE;
                    return KleeneValue::kUnknown;
                }
                if !exp.HasMediaFeature() {
                    self.0 |= FEATURE_UNKNOWN;
                    return KleeneValue::kUnknown;
                }
                let name = exp.MediaFeature();
                self.0 |= if name == "stuck" {
                    FEATURE_STICKY
                } else if name == "snapped" {
                    FEATURE_SNAP
                } else if name == "scrollable" {
                    FEATURE_SCROLLABLE
                } else if name == "scrolled" {
                    FEATURE_SCROLLED
                } else if name == "fallback" {
                    FEATURE_ANCHORED
                } else if exp.IsInlineSizeDependent() {
                    FEATURE_INLINE_SIZE
                } else if exp.IsBlockSizeDependent() {
                    FEATURE_BLOCK_SIZE
                } else {
                    let mut flags = 0;
                    if exp.IsWidthDependent() {
                        flags |= FEATURE_WIDTH;
                    }
                    if exp.IsHeightDependent() {
                        flags |= FEATURE_HEIGHT;
                    }
                    flags
                };
                KleeneValue::kUnknown
            }
            fn EvaluateUnknown(&mut self, _: &foundation::String) -> KleeneValue {
                self.0 |= FEATURE_UNKNOWN;
                KleeneValue::kUnknown
            }
            fn EnterFunction(&mut self, name: &AtomicString) {
                if name == "style" {
                    self.0 |= FEATURE_STYLE;
                }
            }
        }

        let mut collector = FeatureCollector(0);
        if let Some(condition) = query.Query() {
            condition.Evaluate(&mut collector);
        }
        Self {
            name: query.SelectorName(),
            flags: collector.0,
        }
    }

    pub fn SelectsAnyContainer(&self) -> bool {
        self.flags & FEATURE_UNKNOWN == 0
            && (!self.name.IsNull()
                || self.flags
                    & (FEATURE_WIDTH
                        | FEATURE_HEIGHT
                        | FEATURE_INLINE_SIZE
                        | FEATURE_BLOCK_SIZE
                        | FEATURE_STYLE
                        | FEATURE_STICKY
                        | FEATURE_SNAP
                        | FEATURE_SCROLLABLE
                        | FEATURE_SCROLLED
                        | FEATURE_ANCHORED)
                    != 0)
    }
    pub fn HasUnknownFeature(&self) -> bool {
        self.flags & FEATURE_UNKNOWN != 0
    }
    pub fn SelectsSizeContainers(&self) -> bool {
        self.flags & (FEATURE_WIDTH | FEATURE_HEIGHT | FEATURE_INLINE_SIZE | FEATURE_BLOCK_SIZE)
            != 0
    }
    pub fn SelectsStyleOrNameOnlyContainers(&self) -> bool {
        self.flags & FEATURE_STYLE != 0
            || !self.name.IsNull()
                && self.flags
                    & (FEATURE_WIDTH
                        | FEATURE_HEIGHT
                        | FEATURE_INLINE_SIZE
                        | FEATURE_BLOCK_SIZE
                        | FEATURE_STYLE
                        | FEATURE_STICKY
                        | FEATURE_SNAP
                        | FEATURE_SCROLLABLE
                        | FEATURE_SCROLLED
                        | FEATURE_ANCHORED)
                    == 0
    }
    pub fn SelectsScrollStateContainers(&self) -> bool {
        self.flags & (FEATURE_STICKY | FEATURE_SNAP | FEATURE_SCROLLABLE | FEATURE_SCROLLED) != 0
    }
    pub fn SelectsAnchoredContainers(&self) -> bool {
        self.flags & FEATURE_ANCHORED != 0
    }
    fn RequiredType(&self, style: &ComputedStyle) -> u32 {
        let horizontal = IsHorizontalWritingMode(style.GetWritingDirection().GetWritingMode());
        let mut required = 0;
        if self.flags & FEATURE_INLINE_SIZE != 0
            || horizontal && self.flags & FEATURE_WIDTH != 0
            || !horizontal && self.flags & FEATURE_HEIGHT != 0
        {
            required |= 1;
        }
        if self.flags & FEATURE_BLOCK_SIZE != 0
            || horizontal && self.flags & FEATURE_HEIGHT != 0
            || !horizontal && self.flags & FEATURE_WIDTH != 0
        {
            required |= 2;
        }
        if self.SelectsScrollStateContainers() {
            required |= 4;
        }
        if self.SelectsAnchoredContainers() {
            required |= 8;
        }
        required
    }
    fn NameMatches(&self, style: &ComputedStyle) -> bool {
        if self.name.IsNull() {
            return true;
        }
        unsafe { style.ContainerName().Get().as_ref() }.is_some_and(|list| {
            list.GetNames().iter().any(|name| {
                unsafe { name.Get().as_ref() }.is_some_and(|name| name.GetName() == &self.name)
            })
        })
    }
    fn Matches(&self, style: &ComputedStyle) -> bool {
        let required = self.RequiredType(style);
        style.StyleType() == PseudoId::kPseudoIdNone
            && style.ContainerType() & required == required
            && self.NameMatches(style)
    }
    pub fn DependsOnSnap(&self) -> bool {
        self.flags & FEATURE_SNAP != 0
    }
}
