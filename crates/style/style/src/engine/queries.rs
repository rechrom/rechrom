// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Read-only flat-tree and connectivity helpers over the live document.
#![allow(non_snake_case)]
use super::*;
use cssom::editing_style::{
    EditingStyleError, ReplacementStyleOperation, ReplacementStyleResult,
    SerializationStyleOperation,
};
use foundation::scrollbar_part::{ScrollbarPart, ScrollbarPartStyleState};
use layout_style::style::page_style::IPageStyleResolver;

pub type ResolvedStyle = Result<Option<Persistent<ComputedStyle>>, DocumentStyleError>;
#[cfg(feature = "inspector")]
pub type InspectorRules = Vec<(
    String,
    Vec<cssom::CSSDeclaration>,
    Option<(u64, [u32; 4], String)>,
)>;

pub(super) fn OrdinarySignatureElement(document: &StyleDocument, index: usize) -> bool {
    document.Query(index).node.Namespace() == DOMNamespace::kHTML
        && document.TreeScopeRoot(index) == document.Root()
        && document.Traverse(index, StyleRelation::CorrespondingSVGElement).First().is_none()
}

/// Shared queries borrow the live engine. Cache-filling operations require an exclusive borrow.
pub type StyleQuery<'a> = &'a dyn StyleQueries;

// Kept: embedders implement this query surface for their own resident state.
pub trait StyleQueries {
    /// Last successful pass, including a pass with no elements to resolve.
    fn StyleStats(&self) -> StyleUpdateStats;

    // Synchronous lookups can populate caches. A shared view only exposes reads.
    fn EnsureElement(&mut self, element: style_contracts::Element) -> Result<(), DocumentStyleError>;
    fn FirstLine(
        &mut self,
        document: &StyleDocument,
        request: crate::FirstLineStyleRequest<'_>,
    ) -> ResolvedStyle;
    fn Scrollbar(
        &mut self,
        node: u64,
        part: Option<(ScrollbarPart, ScrollbarPartStyleState)>,
    ) -> ResolvedStyle;
    fn PrintPageStyles<'a>(
        &'a mut self,
        document: &'a StyleDocument,
    ) -> Option<Box<dyn IPageStyleResolver + 'a>>;
    fn Serialization(
        &mut self,
        document: &StyleDocument,
        operation: SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, EditingStyleError>;
    fn Replacement(
        &mut self,
        document: &StyleDocument,
        operation: ReplacementStyleOperation,
    ) -> Result<ReplacementStyleResult, EditingStyleError>;
    #[cfg(feature = "inspector")]
    fn InspectorRules(
        &mut self,
        document: &StyleDocument,
        index: usize,
    ) -> Result<InspectorRules, DocumentStyleError>;

    /// A StyleEngine can only be attached to its original Document.
    fn BelongsTo(&self, document: &StyleDocument) -> bool;

    /// Document::NeedsLayoutTreeUpdate (document.cc). A replacement engine
    /// may additionally have work that is not represented on a DOM node.
    fn NeedsStyleUpdate(&self, document: &StyleDocument) -> bool {
        DocumentNeedsStyleUpdate(document)
    }

    /// Compute Element::SetInlineStyleProperty's next declaration for a
    /// typed pixel length. The caller applies it after releasing the view.
    /// A detached document or a missing node has no declaration to edit.
    fn InlineStyleWithPixelValue(
        &self,
        document: &StyleDocument,
        node_id: u64,
        property: CSSPropertyID,
        pixels: f64,
    ) -> Option<crate::queries::CSSInlineDeclarationMutation>;

    /// The engine released its resolvers in StyleEngine::DidDetach
    /// (style_engine.cc:1041-1081).
    fn IsDetached(&self) -> bool;

    /// The Document's CSSOM parser/execution context owner (Document::
    /// elem_sheet_ and the CSSParserContext inputs, style_element.cc:190-283). The
    /// fetcher binds its referrer-policy slot into it.
    fn CSSOMSource(&self) -> Rc<crate::cssom_execution_context::DocumentCSSOMSource>;

    /// Typed diagnostics retained by the last Update: unsupported declarations
    /// are skipped by the cascade and recorded here.
    fn Diagnostics(&self) -> &[DocumentStyleError];

    /// cpp: document.h:1928-1930 Document::GetPropertyRegistry (property_registry.h).
    fn PropertyRegistry(&self) -> &crate::property_registry::PropertyRegistry;

    /// Source Element flags read by touch_adjustment.cc:112-114. The same
    /// compiled selector owner records these flags during element matching.
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, document: &StyleDocument, id: u64) -> bool;

    // Source: StyleEngine::UsesWindowInactiveSelector, style_engine.h:381-385.
    // The active production RuleSets retain this metadata; no CSSOM projection
    // is reparsed at focus/activation time.
    fn UsesWindowInactiveSelector(&self) -> bool;

    /// Whether any active sheet carries an @container rule (the
    /// RuleFeatureSet container-query metadata StyleEngine consults before
    /// UpdateStyleAndLayoutTreeForContainer).
    fn HasContainerQueries(&self) -> bool;

    /// Layout also publishes sizes for container-relative units when
    /// styles use them outside @container rules.
    fn NeedsContainerSizes(&self) -> bool;

    /// Source style_engine.cc:4659-4671. The Page supplies its live preferred
    /// setting; the canonical LayoutObject style is borrowed without projection.
    fn ResolveColorSchemeForEmbedding(
        &self,
        style: Option<&ComputedStyle>,
        preferred: crate::PreferredColorScheme,
    ) -> crate::PreferredColorScheme;

    /// CustomProperty::CSSValueFromComputedStyleInternal
    /// (core/css/properties/longhands/custom_property.cc): the computed value
    /// of custom property `name` on the element `id`, serialized as
    /// getComputedStyle returns it: a registered property's typed value, else
    /// the substituted token stream (CSSUnparsedDeclarationValue over
    /// CSSVariableData::Serialize). `None`: the property has no value.
    /// Blink reads ComputedStyle's StyleVariables; this engine keeps that
    /// owner per element beside the style, with the inherited values shared.
    fn ComputedCustomPropertyValue(
        &self,
        document: &StyleDocument,
        id: u64,
        name: &str,
    ) -> Option<std::string::String>;

    fn CustomPropertyMemoryDiagnostics(&self) -> CustomPropertyMemoryDiagnostics;
}

// The SVG use instance tree is prepared by the frame before matching.
// A CSSOM edit can be pending before the sheet revision advances.
#[inline]
fn DocumentNeedsStyleUpdate(document: &StyleDocument) -> bool {
    let state = document.GetDirtyTraverser();
    document.Query(document.Root()).Has(style_contracts::style_document::StyleNodeState::LifecycleDirty)
        || state.GlobalInputsChanged()
        || state.HasNodeChanges()
        || state.FontsNeedUpdate()
        || (CSS_REGISTRY.Contains(CSSModule::CSSOMEditing) && document.StyleSheets().HasPendingEdits())
}

impl StyleQueries for DocumentStyleEngine {
    fn StyleStats(&self) -> StyleUpdateStats {
        self.last_stats
    }

    fn EnsureElement(&mut self, element: style_contracts::Element) -> Result<(), DocumentStyleError> {
        trace_event::with_provider(self.tracing.clone(), || {
            let doc = self.AttachedDocument()?;
            let mut document = self.BorrowForUpdate(&doc)?;
            self.EnsureElementStyle(&mut *document, element)
        })
    }
    fn FirstLine(
        &mut self,
        document: &StyleDocument,
        request: crate::FirstLineStyleRequest<'_>,
    ) -> ResolvedStyle {
        trace_event::with_provider(self.tracing.clone(), || {
            self.ResolveFirstLineStyle(document, request)
        })
    }
    fn Scrollbar(
        &mut self,
        node: u64,
        part: Option<(ScrollbarPart, ScrollbarPartStyleState)>,
    ) -> ResolvedStyle {
        trace_event::with_provider(self.tracing.clone(), || {
            let doc = self.AttachedDocument()?;
            let mut document = self.BorrowForUpdate(&doc)?;
            match part {
                Some((part, state)) => self.ResolveScrollbarPart(&mut *document, node, part, state),
                None => self.ResolveScrollCorner(&mut *document, node),
            }
        })
    }
    fn PrintPageStyles<'a>(
        &'a mut self,
        document: &'a StyleDocument,
    ) -> Option<Box<dyn IPageStyleResolver + 'a>> {
        trace_event::with_provider(self.tracing.clone(), || {
            self.BindPrintPageStyles(document)
        })
    }
    fn Serialization(
        &mut self,
        document: &StyleDocument,
        operation: SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, EditingStyleError> {
        trace_event::with_provider(self.tracing.clone(), || {
            crate::editing_style::QuerySerializationEditingStyle(self, document, operation, None)
        })
    }
    fn Replacement(
        &mut self,
        document: &StyleDocument,
        operation: ReplacementStyleOperation,
    ) -> Result<ReplacementStyleResult, EditingStyleError> {
        trace_event::with_provider(self.tracing.clone(), || {
            crate::editing_style::QueryReplacementEditingStyle(self, document, operation, None)
        })
    }
    #[cfg(feature = "inspector")]
    fn InspectorRules(
        &mut self,
        document: &StyleDocument,
        index: usize,
    ) -> Result<InspectorRules, DocumentStyleError> {
        trace_event::with_provider(self.tracing.clone(), || {
            self.InspectorRulesForElement(document, index)
        })
    }

    #[inline]
    fn NeedsStyleUpdate(&self, document: &StyleDocument) -> bool {
        !self.inputs.GetDirty().IsEmpty()
            || DocumentNeedsStyleUpdate(document)
            || self.sheet_revision != Some(document.GetDirtyTraverser().SheetRevision())
    }

    #[inline]
    fn BelongsTo(&self, document: &StyleDocument) -> bool {
        self.document == document.Query(document.Root()).DocumentInfo().handle && !self.detached
    }
    fn InlineStyleWithPixelValue(
        &self,
        document: &StyleDocument,
        node_id: u64,
        property: CSSPropertyID,
        pixels: f64,
    ) -> Option<crate::queries::CSSInlineDeclarationMutation> {
        trace_event::with_provider(self.tracing.clone(), || {
            if !self.BelongsTo(document) {
                return None;
            }
            let index = document.FindNodeById(node_id)?;
            let value =
                crate::css_values::numeric(pixels, crate::css_primitive_value::UnitType::kPixels);
            Some(crate::SetInlineCSSPropertyValue(
                &document.Query(index).node.InlineStyle(),
                property,
                value,
                document.Query(document.Root()).DocumentInfo().mode
                    == style_contracts::values::CompatibilityMode::kNoQuirks,
            ))
        })
    }
    #[inline]
    fn IsDetached(&self) -> bool {
        self.detached
    }
    #[inline]
    fn CSSOMSource(&self) -> Rc<crate::cssom_execution_context::DocumentCSSOMSource> {
        self.cssom_document.clone()
    }
    #[inline]
    fn Diagnostics(&self) -> &[DocumentStyleError] {
        &self.diagnostics
    }
    #[inline]
    fn PropertyRegistry(&self) -> &crate::property_registry::PropertyRegistry {
        &self.property_registry
    }
    #[inline]
    fn ChildrenOrSiblingsAffectedByActiveOrHover(&self, document: &StyleDocument, id: u64) -> bool {
        use crate::selector_checker::ElementInvalidationFlag as F;
        let Some(index) = document.FindNodeById(id) else {
            return false;
        };
        let selectors = self.selectors.borrow();
        selectors.ElementHasInvalidationFlag(index, F::ChildrenOrSiblingsAffectedByActive)
            || selectors.ElementHasInvalidationFlag(index, F::ChildrenOrSiblingsAffectedByHover)
    }
    #[inline]
    fn UsesWindowInactiveSelector(&self) -> bool {
        self.rule_set_cache
            .ActiveRules()
            .RuleSets()
            .any(|rules| rules.Features().uses_window_inactive_selector)
    }
    #[inline]
    fn HasContainerQueries(&self) -> bool {
        self.sheet_dependencies.has_container_queries
    }
    #[inline]
    fn NeedsContainerSizes(&self) -> bool {
        self.HasContainerQueries()
            || self
                .container_dependencies
                .first()
                .is_some_and(|deps| !deps.elements.is_empty())
    }
    #[inline]
    fn ResolveColorSchemeForEmbedding(
        &self,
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
    #[inline]
    fn ComputedCustomPropertyValue(
        &self,
        document: &StyleDocument,
        id: u64,
        name: &str,
    ) -> Option<std::string::String> {
        let mut index = document.FindNodeById(id)?;
        let custom = loop {
            if let Some(custom) = self.custom_properties.get(&index) {
                break custom;
            }
            index = FlatTreeStyleParentElement(document, index)?;
        };
        if let Some(value) = custom.registered_values.get(name) {
            return Some(value.CssText().Utf8());
        }
        custom.Get(name).map(|data| data.Serialize().Utf8())
    }
    #[inline]
    fn CustomPropertyMemoryDiagnostics(&self) -> CustomPropertyMemoryDiagnostics {
        let mut stats = CustomPropertyMemoryDiagnostics {
            node_entries: self.custom_properties.len(),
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
        for custom in self.custom_properties.values() {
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
