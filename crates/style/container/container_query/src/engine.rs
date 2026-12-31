// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The selected query engine is shared. Only the per-call evaluator borrows the
//! document, current recalc maps, and already committed container observations.
use crate::{
    ContainerEvaluationContext, ContainerEvaluationEngine, ContainerQueryResult,
    ContainerSelectionContext, ContainerSelectionEngine, ContainerSelector,
    IContainerEvaluationEngine, IContainerSelectionEngine,
};
use dom::persistent_document::DOMNodeType;
use layout_style::style::{computed_style::ComputedStyle, computed_style_constants::PseudoId};
use std::{collections::HashMap, rc::Rc};
use style_model::{
    css_registry::{CSSModule, CSS_REGISTRY},
    kleene_value::KleeneValue,
};
pub use style_sheets::style_rule::ContainerQuery;
use style_sheets::{
    media_queries::{
        media_values_dynamic::{ContainerState, DocumentMediaValues},
        MediaValuesCachedData,
    },
    property_registry::PropertyRegistry,
};
use style_variables::custom_properties::{CustomProperties, EnvironmentVariableResolver};

/// A search can only return a candidate from the supplied flat-tree walk.
/// Keep the arena index private so a replacement cannot restart an axis
/// search at an unrelated (or already visited) element.
pub struct ContainerCandidate<'a> {
    pub context: ContainerSelectionContext<'a>,
    index: usize,
}

/// Candidates are lent in flat-tree order. No cache or mutable document escapes.
pub struct ContainerSearch<'a> {
    runtime: &'a ContainerQueryEvaluator<'a>,
    current: Option<usize>,
    advance: bool,
    selector: Option<&'a ContainerSelector>,
}
impl<'a> Iterator for ContainerSearch<'a> {
    type Item = ContainerCandidate<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.advance {
                self.current = self.runtime.FlatTreeParentElement(self.current?);
            }
            self.advance = true;
            let node = self.current?;
            if let (Some(element), Some(style)) = (
                self.runtime.document.ElementHandle(node),
                self.runtime.style(node),
            ) {
                return Some(ContainerCandidate {
                    context: ContainerSelectionContext {
                        element,
                        style,
                        selector: self.selector,
                    },
                    index: node,
                });
            }
        }
    }
}

pub trait IContainerQueryEngine {
    fn FindContainer<'a>(&self, candidates: ContainerSearch<'a>) -> Option<ContainerCandidate<'a>>;
    fn Evaluate(
        &self,
        request: &ContainerEvaluationContext<'_>,
    ) -> Result<ContainerQueryResult, &'static str>;
    fn DidDetach(&self, _document: dom::Node) {}
}
pub struct ContainerQueryEngine {
    selection: Box<dyn IContainerSelectionEngine>,
    evaluation: Box<dyn IContainerEvaluationEngine>,
}
impl ContainerQueryEngine {
    pub fn new(
        selection: Box<dyn IContainerSelectionEngine>,
        evaluation: Box<dyn IContainerEvaluationEngine>,
    ) -> Self {
        Self {
            selection,
            evaluation,
        }
    }
}
impl Default for ContainerQueryEngine {
    fn default() -> Self {
        Self::new(
            Box::new(ContainerSelectionEngine),
            Box::new(ContainerEvaluationEngine),
        )
    }
}
impl IContainerQueryEngine for ContainerQueryEngine {
    fn FindContainer<'a>(
        &self,
        mut candidates: ContainerSearch<'a>,
    ) -> Option<ContainerCandidate<'a>> {
        candidates.find(|candidate| self.selection.Matches(&candidate.context))
    }
    fn Evaluate(
        &self,
        request: &ContainerEvaluationContext<'_>,
    ) -> Result<ContainerQueryResult, &'static str> {
        self.evaluation.Evaluate(request)
    }
    fn DidDetach(&self, document: dom::Node) {
        self.evaluation.DidDetach(document);
        self.selection.DidDetach(document);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerQueryChange {
    NearestContainer,
    DescendantContainers,
}

/// The per-node ComputedStyle and custom-property maps of a style recalc,
/// keyed by dom arena index. Blink reads both from the Element itself; these
/// side tables hash the index WTF-style (foundation::TrustedIdentityHashMap),
/// not with SipHash, because recalc inserts and probes them per element.
pub type NodeComputedStyleMap =
    foundation::TrustedIdentityHashMap<usize, foundation::Persistent<ComputedStyle>>;
pub type NodeCustomPropertiesMap = foundation::TrustedIdentityHashMap<usize, Rc<CustomProperties>>;

/// Blink ContainerQueryEvaluator (container_query_evaluator.h:32-298): its static
/// FindContainer selection and Eval over the document-owned container state.
/// Immutable inputs needed by Blink's container selection/evaluation.
/// The engine can assemble this from its document-owned snapshots without
/// exporting DOM or evaluator internals across the public StyleEngine boundary.
pub struct ContainerQueryEvaluator<'a> {
    pub engine: &'a dyn IContainerQueryEngine,
    pub document: &'a dom::Document,
    pub media: &'a MediaValuesCachedData,
    pub states: &'a HashMap<usize, ContainerState>,
    pub snapped_dependencies: Option<&'a std::cell::RefCell<std::collections::HashSet<usize>>>,
    pub stored_custom: &'a NodeCustomPropertiesMap,
    pub current_styles: Option<&'a NodeComputedStyleMap>,
    pub current_custom: Option<&'a NodeCustomPropertiesMap>,
    pub environment: Option<&'a dyn EnvironmentVariableResolver>,
    pub registered: Option<&'a PropertyRegistry>,
}

impl ContainerQueryEvaluator<'_> {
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
        // The query fast path walks ancestors eagerly. Unit conversion
        // independently uses FindContainer with a physical-axis selector.
        if !CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            return None;
        }
        let candidate = if pseudo == PseudoId::kPseudoIdNone {
            self.FlatTreeParentElement(subject)
        } else {
            Some(subject)
        };
        self.Select(candidate, None)
    }
    pub fn DetermineStartingElement(
        &self,
        subject: usize,
        pseudo: PseudoId,
        selector: &ContainerSelector,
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
        starting: Option<usize>,
        selector: &ContainerSelector,
    ) -> Option<usize> {
        self.Select(starting, Some(selector))
    }

    fn Select(
        &self,
        starting: Option<usize>,
        selector: Option<&ContainerSelector>,
    ) -> Option<usize> {
        self.engine
            .FindContainer(ContainerSearch {
                runtime: self,
                current: starting,
                advance: false,
                selector,
            })
            .map(|candidate| candidate.index)
    }
    // cpp: css_to_length_conversion_data.cc:49-83. Each axis may select a different ancestor.
    pub fn ContainerUnitSizeForAxis(&self, context: usize, horizontal: bool) -> Option<f64> {
        // cpp: css_to_length_conversion_data.cc:290-298 ContainerSizes::CacheSizeIfNeeded:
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
        let selector = ContainerSelector::ForPhysicalAxis(horizontal);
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
        query: &ContainerQuery,
    ) -> Result<ContainerQueryResult, &'static str> {
        if !CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            return Err("container-queries-disabled");
        }
        if query.Query().is_none() {
            return Ok(ContainerQueryResult {
                value: KleeneValue::kTrue,
                unit_flags: 0,
            });
        };
        let style = self.style(container).ok_or("container-style-unavailable")?;
        // ContainerQueryEvaluator.cc:316-324, dependency survives false matches.
        if ContainerSelector::FromQuery(query).DependsOnSnap() {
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
        self.engine.Evaluate(&ContainerEvaluationContext {
            document: self.document,
            container: self
                .document
                .ElementHandle(container)
                .ok_or("container-style-unavailable")?,
            query,
            values: &values,
            custom: self.custom(container),
            parent_custom: self
                .FlatTreeParentElement(container)
                .and_then(|parent| self.custom(parent)),
            environment: self.environment,
            registered: self.registered,
        })
    }
}
