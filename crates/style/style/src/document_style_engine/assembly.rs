// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Instances selected by the embedder. Only the algorithms are shared across
//! frames. Pending changes and retained style data belong to each Document.
use super::*;
use font_engine::embedder::StyleFontComponents;

#[derive(Clone)]
pub struct StyleComponents {
    pub(super) fonts: StyleFontComponents,
    pub(super) invalidation: Rc<dyn IStyleInvalidationEngine>,
}

impl StyleComponents {
    pub fn new(fonts: StyleFontComponents, invalidation: Rc<dyn IStyleInvalidationEngine>) -> Self {
        Self {
            fonts,
            invalidation,
        }
    }
}

impl Default for StyleComponents {
    fn default() -> Self {
        Self::new(
            StyleFontComponents::default(),
            Rc::new(StyleInvalidationEngine::default()),
        )
    }
}

/// Select recalc subjects after active sheet synchronization. The document
/// builds the traversal paths and restricts an EnsureComputedStyle request to
/// its missing ancestors. A retry receives a fresh context for the same DOM.
// Kept: StyleEngine::InvalidateStyle embedder service, default impl in style.
pub trait IStyleInvalidationEngine {
    fn InvalidateStyle(&self, context: &mut StyleInvalidationContext<'_>);

    /// Release any document-specific entries. Other frames can still be live.
    fn DidDetach(&self, _document: dom::Node) {}
}

/// Blink StyleEngine::InvalidateStyle (style_engine.cc:2448-2454).
/// Selects the affected scopes, schedules each batch and collects its marks.
pub struct StyleInvalidationEngine {
    pub(super) traversal: Box<dyn IInvalidationTraversalEngine>,
    pub(super) rule_sets: Box<dyn IRuleSetInvalidationEngine>,
}

impl StyleInvalidationEngine {
    pub fn new(
        traversal: Box<dyn IInvalidationTraversalEngine>,
        rule_sets: Box<dyn IRuleSetInvalidationEngine>,
    ) -> Self {
        Self {
            traversal,
            rule_sets,
        }
    }
}

impl Default for StyleInvalidationEngine {
    fn default() -> Self {
        Self::new(
            Box::new(InvalidationTraversalEngine),
            Box::new(RuleSetInvalidationEngine),
        )
    }
}

/// Live inputs to a single pass. RuleSets, selector flags and retained
/// signatures stay inside Style. No borrow survives the call.
pub struct StyleInvalidationContext<'a> {
    pub(super) document: &'a Document,
    pub(super) active: &'a ActiveStyleUpdate,
    pub(super) ensure_target: Option<usize>,
    pub(super) active_sheets: &'a [(Rc<CSSStyleSheet>, CascadeOrigin)],
    pub(super) active_sheet_scopes: &'a [Option<usize>],
    pub(super) translated_rule_sets:
        &'a TrustedIdentityHashMap<(u64, u64), Rc<crate::rule_set::RuleSet>>,
    pub(super) typed_sheets:
        &'a TrustedIdentityHashMap<(u64, u64), Rc<crate::parsed_style_sheet::ParsedStyleSheet>>,
    pub(super) selectors: &'a RefCell<SelectorDocumentState>,
    pub(super) interaction: &'a mut InteractionInvalidation,
    pub(super) matches: &'a mut TrustedIdentityHashMap<usize, RetainedRuleSignature>,
    pub(super) viewport_dependent_elements: &'a mut HashSet<usize>,
    pub(super) container_dependencies: &'a mut [ContainerDependencies],
    pub(super) dirty: HashSet<usize>,
    pub(super) incremental_style_candidates: HashSet<usize>,
    pub(super) animation_style_changes: HashSet<usize>,
}

impl<'a> StyleInvalidationContext<'a> {
    /// Includes the pending DOM changes recorded in Document::StyleState.
    pub fn GetDocument(&self) -> &'a Document {
        self.document
    }

    pub fn EnsureTarget(&self) -> Option<dom::Element> {
        self.ensure_target
            .and_then(|index| self.document.ElementHandle(index))
    }

    pub fn NeedsFullRecalc(&self) -> bool {
        self.active.all_dirty
    }

    /// Non-DOM sources that a DOM-only implementation must handle or
    /// conservatively widen to the whole document.
    pub fn HasDependencyChanges(&self) -> bool {
        self.active.rule_sets_changed
            || self.active.environment_changed
            || !self.active.scope_subtree_roots.is_empty()
            || !self.active.changed_tree_scopes.is_empty()
            || !self.interaction.nodes.is_empty()
            || !self.interaction.subtrees.is_empty()
            || !self.interaction.roots.entries().is_empty()
            || self
                .container_dependencies
                .iter()
                .any(|d| !d.invalidated.is_empty())
    }

    /// An ordinary recalc overrides an incremental or animation-only hint.
    /// Handles from another Document and removed elements have no effect.
    pub fn SetNeedsStyleRecalc(&mut self, element: dom::Element) {
        if let Some(index) = element
            .Index(self.document)
            .filter(|&i| ConnectedElement(self.document, i))
        {
            self.dirty.insert(index);
            self.incremental_style_candidates.remove(&index);
            self.animation_style_changes.remove(&index);
        }
    }

    pub fn InvalidateAll(&mut self) {
        AddSubtree(self.document, self.document.Root(), &mut self.dirty);
        self.incremental_style_candidates.clear();
        self.animation_style_changes.clear();
    }
}
