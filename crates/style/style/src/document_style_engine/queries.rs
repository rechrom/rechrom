// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Read-only flat-tree and connectivity helpers over the live document.
#![allow(non_snake_case)]
use super::*;

// cpp: ElementTraversal and TreeScope traversal. Historical arena entries
// have no role in active selector invalidation. Each connected shadow scope is
// entered once through its existing DOM owner, including hidden DOM elements.
pub(super) fn ConnectedElements(document: &Document) -> impl Iterator<Item = usize> + '_ {
    let mut stack = document.ActiveTreeScopes();
    stack.reverse();
    std::iter::from_fn(move || loop {
        let index = stack.pop()?;
        let node = document.Node(index);
        stack.extend(node.Children().iter().rev().copied());
        if node.Type() == DOMNodeType::kElement {
            return Some(index);
        }
    })
}

pub(super) fn ConnectedElement(document: &Document, index: usize) -> bool {
    if index >= document.NodeCount() || document.Node(index).Type() != DOMNodeType::kElement {
        return false;
    }
    document.IsConnectedToDocument(index)
}

// cpp: flat_tree_traversal.cc:104-123,161-191. DOM owns both named and manual
// assignment; Style consumes only the active, ordered assigned-node view.
pub(super) fn AssignedNodesForSlot(document: &Document, slot: usize) -> Vec<usize> {
    document.AssignedNodes(slot)
}

pub(super) fn FlatTreeStyleParentElement(document: &Document, index: usize) -> Option<usize> {
    let parent = document.Node(index).Parent()?;
    if document.Node(parent).Type() == DOMNodeType::kElement {
        if document.ShadowRoot(parent).is_some() {
            return document.AssignedSlot(index);
        }
        if document.IsSlotSupportingAssignment(parent)
            && !AssignedNodesForSlot(document, parent).is_empty()
        {
            return None;
        }
        return Some(parent);
    }
    document.ShadowHost(parent)
}

pub(super) fn OrdinarySignatureElement(document: &Document, index: usize) -> bool {
    document.Node(index).Namespace() == DOMNamespace::kHTML
        && document.TreeScopeRoot(index) == document.Root()
        && document.CorrespondingSVGElement(index).is_none()
}

/// The Style engine's read door: a borrowed, read-only view over the live
/// StyleEngine owner (Blink callers read `GetDocument().GetStyleEngine()`
/// directly). Nothing here mutates or snapshots engine state.
#[derive(Clone, Copy)]
pub struct StyleQuery<'a> {
    pub(super) engine: &'a DocumentStyleEngine,
}

impl<'a> StyleQuery<'a> {
    /// The engine released its resolvers in StyleEngine::DidDetach
    /// (style_engine.cc:1041-1081).
    pub fn IsDetached(self) -> bool {
        self.engine.detached
    }

    /// The Document's CSSOM parser/execution context owner (Document::
    /// elem_sheet_ and the CSSParserContext inputs, style_element.cc:190-283). The
    /// fetcher binds its referrer-policy slot into it.
    pub fn CSSOMSource(self) -> Rc<crate::cssom_execution_context::DocumentCSSOMSource> {
        self.engine.cssom_document.clone()
    }

    /// Typed diagnostics retained by the last Update: unsupported declarations
    /// are skipped by the cascade and recorded here.
    pub fn Diagnostics(self) -> &'a [DocumentStyleError] {
        &self.engine.diagnostics
    }

    /// cpp: document.h:1928-1930 Document::GetPropertyRegistry (property_registry.h).
    pub fn PropertyRegistry(self) -> &'a crate::property_registry::PropertyRegistry {
        &self.engine.property_registry
    }

    /// Source Element flags read by touch_adjustment.cc:112-114. The same
    /// compiled selector owner records these flags during element matching.
    pub fn ChildrenOrSiblingsAffectedByActiveOrHover(self, document: &Document, id: u64) -> bool {
        use crate::selector_checker::ElementInvalidationFlag as F;
        let Some(index) = document.FindNodeById(id) else {
            return false;
        };
        let selectors = self.engine.selectors.borrow();
        selectors.ElementHasInvalidationFlag(index, F::ChildrenOrSiblingsAffectedByActive)
            || selectors.ElementHasInvalidationFlag(index, F::ChildrenOrSiblingsAffectedByHover)
    }

    // Source: StyleEngine::UsesWindowInactiveSelector, style_engine.h:381-385.
    // The active production RuleSets retain this metadata; no CSSOM projection
    // is reparsed at focus/activation time.
    pub fn UsesWindowInactiveSelector(self) -> bool {
        self.engine
            .translated_rule_sets
            .values()
            .any(|rules| rules.Features().uses_window_inactive_selector)
    }

    /// StyleEngine::GetFontSelector (style_engine.h): the FontCache the
    /// Document's CSSFontSelector was created over (the Page's FontEngine,
    /// css_font_selector.cc). None for an engine built without a selector.
    pub fn FontEngine(self) -> Option<&'a font_engine::FontEngineHandle> {
        self.engine
            .font_selector
            .as_ref()
            .map(|selector| selector.FontEngine())
    }

    /// Whether any active sheet carries an @container rule (the
    /// RuleFeatureSet container-query metadata StyleEngine consults before
    /// UpdateStyleAndLayoutTreeForContainer).
    pub fn HasContainerQueries(self) -> bool {
        if !CSS_REGISTRY.Contains(CSSModule::ContainerQueries) {
            return false;
        }
        self.engine.active_sheets.iter().any(|(sheet, _)| {
            sheet
                .rules
                .iter()
                .any(|rule| !rule.container_conditions.is_empty())
        })
    }

    /// Layout also publishes sizes for container-relative units when
    /// styles use them outside @container rules.
    pub fn NeedsContainerSizes(self) -> bool {
        self.HasContainerQueries()
            || self.engine.container_dependencies.first().is_some_and(|deps| !deps.elements.is_empty())
    }

    /// Source style_engine.cc:4659-4671. The Page supplies its live preferred
    /// setting; the canonical LayoutObject style is borrowed without projection.
    pub fn ResolveColorSchemeForEmbedding(
        self,
        style: Option<&ComputedStyle>,
        preferred: crate::PreferredColorScheme,
    ) -> crate::PreferredColorScheme {
        if style.is_none_or(|style| style.ColorSchemeFlagsIsNormal()) {
            return preferred;
        }
        if style.expect("embedding style").DarkColorScheme() {
            crate::PreferredColorScheme::kDark
        } else {
            crate::PreferredColorScheme::kLight
        }
    }

    /// CustomProperty::CSSValueFromComputedStyleInternal
    /// (core/css/properties/longhands/custom_property.cc): the computed value
    /// of custom property `name` on the element `id`, serialized as
    /// getComputedStyle returns it: a registered property's typed value, else
    /// the substituted token stream (CSSUnparsedDeclarationValue over
    /// CSSVariableData::Serialize). `None`: the property has no value.
    /// Blink reads ComputedStyle's StyleVariables; this engine keeps that
    /// owner per element beside the style, with the inherited values shared.
    pub fn ComputedCustomPropertyValue(
        self,
        document: &Document,
        id: u64,
        name: &str,
    ) -> Option<std::string::String> {
        let mut index = document.FindNodeById(id)?;
        let custom = loop {
            if let Some(custom) = self.engine.custom_properties.get(&index) {
                break custom;
            }
            index = FlatTreeStyleParentElement(document, index)?;
        };
        if let Some(value) = custom.registered_values.get(name) {
            return Some(value.CssText().Utf8());
        }
        custom.Get(name).map(|data| data.Serialize().Utf8())
    }

    pub fn CustomPropertyMemoryDiagnostics(self) -> CustomPropertyMemoryDiagnostics {
        let mut stats = CustomPropertyMemoryDiagnostics {
            node_entries: self.engine.custom_properties.len(),
            ..Default::default()
        };
        // All four sets track live allocation identities only. Keep separate
        // domains, but share the same usize-keyed set implementation.
        let (mut records, mut maps, mut registered, mut data) = (
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
        );
        for custom in self.engine.custom_properties.values() {
            if !records.insert(Rc::as_ptr(custom) as usize) {
                continue;
            }
            stats.custom_records += 1;
            if maps.insert(custom.values.root_id()) {
                stats.value_maps += 1;
                stats.value_entries += custom.values.len();
                stats.value_key_capacity += custom
                    .values
                    .keys()
                    .map(std::string::String::capacity)
                    .sum::<usize>();
                stats.value_bucket_payload_capacity_estimate += custom.values.storage_nodes()
                    * std::mem::size_of::<(std::string::String, ComputedVariableValue)>();
                for value in custom.values.values() {
                    if let ComputedVariableValue::Data(value) = value {
                        if data.insert(Rc::as_ptr(value) as usize) {
                            stats.variable_data_owners += 1;
                            stats.token_inline_capacity += value.tokens.capacity()
                                * std::mem::size_of::<crate::css_values::VariableToken>();
                        }
                    }
                }
            }
            if registered.insert(custom.registered_values.root_id()) {
                stats.registered_maps += 1;
                stats.registered_entries += custom.registered_values.len();
                stats.registered_key_capacity += custom
                    .registered_values
                    .keys()
                    .map(std::string::String::capacity)
                    .sum::<usize>();
            }
        }
        stats
    }
}
