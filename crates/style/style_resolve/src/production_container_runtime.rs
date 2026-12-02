// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Document-tree owner for production container-query selection and evaluation.
//!
//! Selection follows container_query_evaluator.cc:136-173 and selector feature
//! collection follows container_selector.cc:15-106. Conditions stay owned by
//! the translated `media_query_container::EvalContainerNode` path.
#![allow(non_snake_case, dead_code)]

use crate::{
    custom_properties::{
        AttributeResolutionState, AttributeResolver, CustomProperties,
        EnvironmentVariableResolver, SubstitutionContext,
    },
    media_queries::production_container_query::{
        ContainerState, ContainerStyleResolver, DocumentMediaValues,
        RegisteredContainerPropertyResolver,
    },
    production_attribute_source::PersistentAttributeSource,
    style_resolver_state::ComputedStyleHandle,
};
use style_match::{match_result::MatchResult, media_query_result::MediaQueryResultFlags};
use style_model::kleene_value::KleeneValue;
use style_parser::production_css_value::{CSSUnparsedDeclarationValue, Value};
use style_sheets::media_queries::{
    conditional_exp_node::ConditionalExpNodeVisitor,
    media_query_evaluator::MediaQueryEvaluator,
    media_query_exp::{MediaQueryExp, MediaQueryExpValue},
    MediaValuesCachedData,
};

/// The typed container query that RuleSet container intervals carry
/// (style_rule.h StyleRuleContainer::GetContainerQuery).
pub type ProductionContainerQuery = style_sheets::style_rule::ContainerQuery;
use dom::persistent_document::{DOMNamespace, DOMNodeType};
use foundation::{AtomicString, IsHorizontalWritingMode};
use layout_style::style::{computed_style::ComputedStyle, computed_style_constants::PseudoId};
use std::{cell::Cell, collections::HashMap, rc::Rc};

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
pub struct ProductionContainerSelector {
    name: AtomicString,
    flags: u16,
}

impl ProductionContainerSelector {
    // cpp: css_to_length_conversion_data.cc:49-61
    // Container-relative units select independently for each physical axis.
    fn ForPhysicalAxis(horizontal: bool) -> Self {
        Self {
            name: AtomicString::default(),
            flags: if horizontal {
                FEATURE_WIDTH
            } else {
                FEATURE_HEIGHT
            },
        }
    }

    pub fn FromQuery(query: &ProductionContainerQuery) -> Self {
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
    fn SelectsStyleOrNameOnlyContainers(&self) -> bool {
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
    fn SelectsScrollStateContainers(&self) -> bool {
        self.flags & (FEATURE_STICKY | FEATURE_SNAP | FEATURE_SCROLLABLE | FEATURE_SCROLLED) != 0
    }
    fn SelectsAnchoredContainers(&self) -> bool {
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
    pub fn SetDependencyFlags(&self, result: &mut MatchResult) {
        if self.SelectsSizeContainers() {
            result.SetDependsOnSizeContainerQueries();
        }
        if self.SelectsStyleOrNameOnlyContainers() {
            result.SetDependsOnStyleContainerQueries();
        }
        if self.SelectsScrollStateContainers() {
            result.SetDependsOnScrollStateContainerQueries();
        }
        if self.SelectsAnchoredContainers() {
            result.SetDependsOnAnchoredContainerQueries();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProductionContainerChange {
    NearestContainer,
    DescendantContainers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProductionContainerEvaluation {
    pub value: KleeneValue,
    pub unit_flags: u32,
}

/// Immutable collaborators needed by Blink's container selection/evaluation.
/// The engine can assemble this from its document-owned snapshots without
/// exporting DOM or evaluator internals across the public StyleEngine boundary.
pub struct ProductionContainerRuntime<'a> {
    pub document: &'a dom::Document,
    pub media: &'a MediaValuesCachedData,
    pub states: &'a HashMap<usize, ContainerState>,
    pub snapped_dependencies: Option<&'a std::cell::RefCell<std::collections::HashSet<usize>>>,
    pub stored_custom: &'a HashMap<usize, Rc<CustomProperties>>,
    pub current_styles: Option<&'a HashMap<usize, ComputedStyleHandle>>,
    pub current_custom: Option<&'a HashMap<usize, Rc<CustomProperties>>>,
    pub environment: Option<&'a dyn EnvironmentVariableResolver>,
    pub registered: Option<&'a dyn RegisteredContainerPropertyResolver>,
}

impl ProductionContainerRuntime<'_> {
    fn style(&self, node: usize) -> Option<&ComputedStyle> {
        self.current_styles
            .and_then(|styles| styles.get(&node))
            .and_then(|style| unsafe { style.Get().as_ref() })
            .or_else(|| {
                self.document
                    .ResolvedStyleFor(node)
                    .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() })
            })
    }
    pub fn custom(&self, node: usize) -> Option<&CustomProperties> {
        self.current_custom
            .and_then(|custom| custom.get(&node))
            .or_else(|| self.stored_custom.get(&node))
            .map(Rc::as_ref)
    }
    /// cpp: flat_tree_traversal.cc:131-159. Container selection walks the
    /// rendered flat tree: a distributed light child belongs to its assigned
    /// slot, a shadow-root child belongs to the host, and fallback slot
    /// children disappear while that slot has assigned nodes.
    pub fn FlatTreeParentElement(&self, node: usize) -> Option<usize> {
        let parent = self.document.Node(node).Parent()?;
        if self.document.Node(parent).Type() == DOMNodeType::kElement {
            if self.document.ShadowRoot(parent).is_some() {
                return self.document.AssignedSlot(node);
            }
            if self.document.IsSlotSupportingAssignment(parent) {
                let has_assigned_nodes =
                    self.document.OwnerShadowHost(parent).is_some_and(|host| {
                        self.document
                            .Node(host)
                            .Children()
                            .iter()
                            .any(|&child| self.document.AssignedSlot(child) == Some(parent))
                    });
                return (!has_assigned_nodes).then_some(parent);
            }
            return Some(parent);
        }
        self.document.ShadowHost(parent)
    }
    /// cpp: style_recalc_context.h / style_engine traversal. Blink carries
    /// this value down the recalc tree so size queries can begin at the first
    /// possible size container instead of the ordinary flat-tree parent.
    pub fn NearestSizeContainer(&self, subject: usize) -> Option<usize> {
        self.NearestSizeContainerForStyleRequest(subject, PseudoId::kPseudoIdNone)
    }

    /// cpp: style_recalc_context.cc:15-37,73-77. Pseudo style recalc starts
    /// from the originating element itself; ordinary element recalc starts at
    /// its flat-tree parent. The production requests currently exposed here
    /// (::before/::after/::first-letter/::placeholder) are not layout siblings
    /// of their originating element.
    pub fn NearestSizeContainerForStyleRequest(
        &self,
        subject: usize,
        pseudo: PseudoId,
    ) -> Option<usize> {
        let mut candidate = if pseudo == PseudoId::kPseudoIdNone {
            self.FlatTreeParentElement(subject)
        } else {
            Some(subject)
        };
        while let Some(node) = candidate {
            if self.style(node).is_some_and(|style| {
                style.StyleType() == PseudoId::kPseudoIdNone && style.ContainerType() & 3 != 0
            }) {
                return Some(node);
            }
            candidate = self.FlatTreeParentElement(node);
        }
        None
    }
    pub fn DetermineStartingElement(
        &self,
        subject: usize,
        pseudo: PseudoId,
        selector: &ProductionContainerSelector,
        nearest_size_container: Option<usize>,
    ) -> Option<usize> {
        if selector.SelectsSizeContainers() {
            // cpp: container_query_evaluator.cc:160-166. A missing recalc
            // context value means there is no possible size container; do not
            // substitute the ordinary parent walk.
            return nearest_size_container;
        }
        if pseudo != PseudoId::kPseudoIdNone {
            Some(subject)
        } else {
            self.FlatTreeParentElement(subject)
        }
    }
    pub fn FindContainer(
        &self,
        mut starting: Option<usize>,
        selector: &ProductionContainerSelector,
    ) -> Option<usize> {
        while let Some(node) = starting {
            if self.document.Node(node).Type() == DOMNodeType::kElement {
                if self
                    .style(node)
                    .is_some_and(|style| selector.Matches(style))
                {
                    return Some(node);
                }
            }
            starting = self.FlatTreeParentElement(node);
        }
        None
    }
    // cpp: css_to_length_conversion_data.cc:49-83
    // Width and height may come from different eligible ancestors. A size
    // container whose evaluator has no completed observation is skipped for
    // this axis; the caller performs Chromium's small-viewport fallback.
    pub fn ContainerUnitSizeForAxis(&self, context: usize, horizontal: bool) -> Option<f64> {
        // cpp: css_to_length_conversion_data.cc ContainerSizes::Cache*:
        // Blink finds the size container lazily, only when a container-
        // relative unit is evaluated. This eager adapter keeps the same
        // result without the ancestor walk when no container has a completed
        // observation for this axis: every walk would then end in None.
        let any_observed = self.states.values().any(|state| {
            if horizontal {
                state.width.is_some()
            } else {
                state.height.is_some()
            }
        });
        if !any_observed {
            return None;
        }
        let selector = ProductionContainerSelector::ForPhysicalAxis(horizontal);
        let mut starting = Some(context);
        while let Some(container) = self.FindContainer(starting, &selector) {
            let size = self.states.get(&container).and_then(|state| {
                if horizontal {
                    state.width
                } else {
                    state.height
                }
            });
            if size.is_some() {
                return size;
            }
            starting = self.FlatTreeParentElement(container);
        }
        None
    }

    pub fn ContainerUnitSizes(&self, context: usize) -> (Option<f64>, Option<f64>) {
        (
            self.ContainerUnitSizeForAxis(context, true),
            self.ContainerUnitSizeForAxis(context, false),
        )
    }
    fn root_style(&self, mut node: usize) -> Option<&ComputedStyle> {
        let mut root = node;
        while let Some(parent) = self.FlatTreeParentElement(node) {
            root = parent;
            node = parent;
        }
        self.style(root)
    }
    pub fn Evaluate(
        &self,
        container: usize,
        query: &ProductionContainerQuery,
    ) -> Result<ProductionContainerEvaluation, &'static str> {
        let Some(condition) = query.Query() else {
            return Ok(ProductionContainerEvaluation {
                value: KleeneValue::kTrue,
                unit_flags: 0,
            });
        };
        let style = self.style(container).ok_or("container-style-unavailable")?;
        // ContainerQueryEvaluator.cc:316-324, dependency survives false matches.
        if ProductionContainerSelector::FromQuery(query).flags & FEATURE_SNAP != 0 {
            if let Some(dependencies) = self.snapped_dependencies {
                dependencies.borrow_mut().insert(container);
            }
        }
        let values = DocumentMediaValues::ForContainer(
            self.document,
            container,
            self.media,
            style,
            self.states.get(&container),
        );
        let root = self
            .root_style(container)
            .ok_or("container-root-style-unavailable")?;
        let values = values.WithRootStyle(root);
        let empty = CustomProperties::default();
        let custom = self.custom(container).unwrap_or(&empty);
        let parent_custom = self
            .FlatTreeParentElement(container)
            .and_then(|parent| self.custom(parent));
        let source = PersistentAttributeSource::new(
            self.document,
            container,
            self.document.Node(container).Namespace() == DOMNamespace::kHTML,
        );
        struct AttributeState(Cell<bool>);
        impl AttributeResolutionState for AttributeState {
            fn SetHasAttrFunction(&self) {
                self.0.set(true)
            }
        }
        let attribute_state = AttributeState(Cell::new(false));
        let attributes = AttributeResolver::new(&source, &attribute_state, false);
        let unsupported = Cell::new(None);
        let resolver = ContainerStyleResolver {
            node: container,
            values: &values,
            custom,
            parent_custom,
            substitution: SubstitutionContext {
                environment: self.environment,
                attributes: Some(&attributes),
            },
            registered: self.registered,
            unsupported: &unsupported,
        };
        // cpp: container_query_evaluator.cc: the evaluator reads the
        // container's CSSContainerValues.
        let evaluator = MediaQueryEvaluator::new(&values);
        let mut flags = MediaQueryResultFlags::default();
        let value = crate::media_queries::media_query_container::EvalContainerNode(
            &evaluator,
            condition,
            Some(&mut flags),
            &resolver,
        );
        if attribute_state.0.get() {
            unsupported.set(Some("container-query-attr-dependency"));
        }
        if let Some(operation) = unsupported.get() {
            return Err(operation);
        }
        Ok(ProductionContainerEvaluation {
            value,
            unit_flags: flags.unit_flags,
        })
    }
}

pub fn ApplyContainerUnitDependencies(unit_flags: u32, result: &mut MatchResult) {
    if unit_flags & MediaQueryExpValue::<()>::kDynamicViewport != 0 {
        result.SetDependsOnDynamicViewportUnits();
    }
    if unit_flags
        & (MediaQueryExpValue::<()>::kStaticViewport | MediaQueryExpValue::<()>::kContainer)
        != 0
    {
        result.SetDependsOnStaticViewportUnits();
    }
    if unit_flags & MediaQueryExpValue::<()>::kRootRelative != 0 {
        result.SetDependsOnRootUnitContainerQueries();
    }
}
