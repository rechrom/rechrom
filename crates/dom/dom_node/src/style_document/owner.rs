// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Single-scope HTML state and the document operations that require a live owner.
//! Each operation is explicit. Tree matching only depends on IStyleDocument.
use super::IStyleDocument;

use crate::persistent_document::*;
use crate::{document_base_url::DocumentURLValue, Document, DOM};
use cssom::CSSStyleSheet;
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle;
use memory_allocator::MemoryAllocator;
use std::{collections::BTreeMap, rc::Rc};

use super::{StyleState, StyleUpdateImpact};
use crate::style_state::{StyleDependencies, StyleUpdateStats};
use layout_style::style::computed_style_constants::PseudoId;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Opt in to the single-scope HTML implementation for a host without browser
/// services. Indices must be dense and stable. Call InvalidateAllStyles on
/// tree edits. GetDirtyTraverser and StyleSheets borrow this context's state
/// and sheets. Native controls, shadow DOM, animation and network are absent.
pub trait IStandaloneStyleDocument: IStyleDocument + 'static {
    fn Context(&self) -> &StyleDocumentContext;
    fn ContextMut(&mut self) -> &mut StyleDocumentContext;
    fn Len(&self) -> usize;

    /// Override for hosts with their own stable ID index. Dense, one-based
    /// node IDs have a constant-time lookup without a second table.
    fn IndexForId(&self, id: u64) -> Option<usize> {
        if let Some(i) = id.checked_sub(1).and_then(|n| usize::try_from(n).ok()) {
            if i < self.Len() && self.Query(i).node.Id() == id {
                return Some(i);
            }
        }
        (0..self.Len()).find(|&i| self.Query(i).node.Id() == id)
    }
}

/// Per-host state, separate from the caller's tree and computed styles.
pub struct StyleDocumentContext {
    pub changes: StyleState,
    pub sheets: Vec<CSSStyleSheet>,
    arena: u64,
    revision: u64,
    allocator: MemoryAllocator,
    sheet_allocator: cssom::StyleSheetAllocators,
    pending: bool,
    base: Rc<DocumentURLValue>,
    security: SecurityContext,
    pub settings: StyleSettings,
    lifetime: Arc<AtomicBool>,
    counter: Rc<style_values::css_use_counter::CSSUseCounter>,
    resources: BTreeMap<usize, ResolvedStyleResources>,
    no_resources: ResolvedStyleResources,
    viewport: Option<Persistent<ComputedStyle>>,
    hover: Option<crate::Element>,
    active: Option<crate::Element>,
}

impl StyleDocumentContext {
    pub fn Root(&self, index: usize, node: &DOMNode, node_count: usize) -> super::StyleRoot<'_> {
        super::StyleRoot {
            index,
            handle: crate::Node {
                arena_id: self.arena,
                node_id: node.Id(),
            },
            node_count,
            mode: CompatibilityMode::kNoQuirks,
            settings: &self.settings,
        }
    }

    pub fn InvalidateAllStyles(&mut self) {
        self.revision += 1;
        self.changes.all_dirty = true;
    }

    /// Combine supplied control state with the current pointer targets.
    pub fn NodeView<'a>(
        &self,
        node: &'a DOMNode,
        style: Option<&'a ResolvedNodeStyle>,
        mut flags: super::StyleNodeFlags,
        text: &'a [u16],
    ) -> super::StyleNodeView<'a> {
        use super::StyleNodeState::{Active, Hover};
        let matches = |e: crate::Element| e.ArenaId() == self.arena && e.Id() == node.Id();
        if self.hover.is_some_and(matches) {
            flags.Set(Hover, true);
        }
        if self.active.is_some_and(matches) {
            flags.Set(Active, true);
        }
        super::StyleNodeView::new(node, style, flags, text)
    }

    pub fn StyleSheets(&self, root: usize) -> super::StyleSheetCollection<'_> {
        super::StyleSheetCollection::new(root, &self.sheets, &self.sheet_allocator, self.pending)
    }

    pub fn MarkCSSOMEditsPending(&mut self) {
        self.pending = true;
    }
}

impl Default for StyleDocumentContext {
    fn default() -> Self {
        let allocator = MemoryAllocator::default();
        Self {
            changes: Default::default(),
            sheets: vec![],
            arena: NEXT_ARENA_ID.fetch_add(1, Ordering::Relaxed),
            revision: 1,
            sheet_allocator: cssom::StyleSheetAllocators::new(allocator.child("StyleSheets")),
            allocator,
            pending: false,
            base: DocumentURLValue::Absolute("about:blank"),
            security: SecurityContext::NewInitial(Rc::new(SecurityOriginSchemeRegistry::default())),
            settings: {
                let mut settings = StyleSettings::default();
                settings.text_areas_are_resizable = false;
                settings
            },
            lifetime: Arc::new(AtomicBool::new(true)),
            counter: Default::default(),
            resources: Default::default(),
            no_resources: Default::default(),
            viewport: None,
            hover: None,
            active: None,
        }
    }
}
impl Drop for StyleDocumentContext {
    fn drop(&mut self) {
        self.lifetime.store(false, Ordering::Release);
    }
}

/// Keys identify the live tree, selector filter owner and membership epoch.
/// A missing key disables cross-pass reuse for that cache.
#[derive(Clone, Copy, Default)]
pub struct StyleCacheKeys {
    pub tree_version: u64,
    pub membership: Option<(crate::Node, u64)>,
    pub selector_filter: Option<(crate::Node, u64)>,
}

pub type StyleDocument = dyn IStyleDocumentOwner;

/// A full browser pass synchronizes mutable owners in order. CSSOM edits
/// precede matching. A generated parent is resolved after the element style
/// has reached the document. Publish dependencies only after success.

pub trait IStyleDocumentOwner: IStyleDocument + 'static {
    fn StyleCacheKeys(&self) -> StyleCacheKeys;
    fn StyleCacheAllocators(&self) -> super::StyleCacheAllocators<'_>;
    fn StyleImageFor(&self, source: &str) -> super::StyleImageResource<'_>;
    fn ResolvedStyleResourcesFor(&self, node: usize) -> &ResolvedStyleResources;
    fn CSSParserEnvironment(&self) -> super::CSSParserEnvironment<'_>;
    fn RenderingReadyForAnimations(&self) -> bool;
    fn NeedsLifecycleStyleUpdate(&self) -> bool;
    fn SelectSourceFeatures(&self) -> DOMSelectSourceFeatures;
    fn FocusForStyle(&self) -> super::StyleFocus;
    fn InvalidateAllStyles(&mut self);
    fn InvalidateStylesForFontMetrics(&mut self);
    fn RecordScrollbarFontDependency(&mut self, index: usize);
    fn SetViewportStyle(&mut self, style: Persistent<ComputedStyle>);
    fn FinishStyleUpdate(
        &mut self,
        stats: StyleUpdateStats,
        impact: StyleUpdateImpact,
        dependencies: Option<StyleDependencies>,
    );
    fn AppendStyleSheet(&mut self, sheet: CSSStyleSheet);
    fn CommitCSSOMEdits(
        &mut self,
        materialize: &mut dyn FnMut(&CSSStyleSheet) -> Option<CSSStyleSheet>,
    );
    fn SetResolvedStyleResources(&mut self, index: usize, resources: ResolvedStyleResources);
    fn SetUserActionTargets(
        &mut self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>,
    );
    // Blink Element::RecalcOwnStyle, element.cc:5725-5752. Update membership
    // even when the computed style compares equal. Resolve the generated
    // parent after releasing the exclusive element borrow.
    fn DidStyleElement(
        &mut self,
        index: usize,
        cleared: bool,
        ensure: bool,
    ) -> Option<(usize, Persistent<ComputedStyle>)>;
    fn SetOverscrollParent(&mut self, index: usize, style: Persistent<ComputedStyle>);
}
impl IStyleDocumentOwner for Document {
    #[inline]
    fn StyleCacheKeys(&self) -> StyleCacheKeys {
        StyleCacheKeys {
            tree_version: self.DomTreeVersion(),
            membership: self.CollectionMembershipKey(),
            selector_filter: self.SelectorFilterKey(),
        }
    }
    #[inline]
    fn StyleCacheAllocators(&self) -> super::StyleCacheAllocators<'_> {
        super::StyleCacheAllocators {
            selectors: self.SelectorCacheAllocator(),
            properties: self.MatchedPropertiesAllocator(),
        }
    }
    #[inline]
    fn StyleImageFor(&self, source: &str) -> super::StyleImageResource<'_> {
        Document::StyleImageFor(self, source)
    }
    #[inline]
    fn ResolvedStyleResourcesFor(&self, node: usize) -> &ResolvedStyleResources {
        self.ResolvedStyleResourcesFor(node)
    }
    #[inline]
    fn CSSParserEnvironment(&self) -> super::CSSParserEnvironment<'_> {
        self.CSSParserEnvironment()
    }
    #[inline]
    fn RenderingReadyForAnimations(&self) -> bool {
        self.RenderingHasBegun() || self.GetRenderBlockingResourceManager().is_none()
    }
    #[inline]
    fn NeedsLifecycleStyleUpdate(&self) -> bool {
        self.Lifecycle().GetState() < crate::document_lifecycle::LifecycleState::StyleClean
            || self.NeedsSVGUseInstanceUpdate()
    }
    #[inline]
    fn SelectSourceFeatures(&self) -> DOMSelectSourceFeatures {
        self.SelectSourceFeatures()
    }
    #[inline]
    fn FocusForStyle(&self) -> super::StyleFocus {
        self.FocusForStyle()
    }
    #[inline]
    fn InvalidateAllStyles(&mut self) {
        self.InvalidateAllStyles()
    }
    #[inline]
    fn InvalidateStylesForFontMetrics(&mut self) {
        self.InvalidateStylesForFontMetrics();
    }
    #[inline]
    fn RecordScrollbarFontDependency(&mut self, index: usize) {
        self.SetScrollbarPseudoElementStylesDependOnFontMetrics(index, true);
    }
    #[inline]
    fn SetViewportStyle(&mut self, style: Persistent<ComputedStyle>) {
        self.SetViewportStyle(style)
    }
    #[inline]
    fn FinishStyleUpdate(
        &mut self,
        stats: StyleUpdateStats,
        impact: StyleUpdateImpact,
        dependencies: Option<StyleDependencies>,
    ) {
        self.StyleStateMut()
            .FinishStyleUpdate(stats, impact, dependencies)
    }
    #[inline]
    fn AppendStyleSheet(&mut self, sheet: CSSStyleSheet) {
        self.AppendStyleSheet(sheet)
    }
    #[inline]
    fn CommitCSSOMEdits(
        &mut self,
        materialize: &mut dyn FnMut(&CSSStyleSheet) -> Option<CSSStyleSheet>,
    ) {
        self.CommitCSSOMEdits(materialize)
    }
    #[inline]
    fn SetResolvedStyleResources(&mut self, index: usize, resources: ResolvedStyleResources) {
        self.SetResolvedStyleResources(index, resources);
    }
    #[inline]
    fn SetUserActionTargets(
        &mut self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>,
    ) {
        self.SetUserActionTargets(hover, active)
    }
    #[inline]
    // Blink Element::RecalcOwnStyle, element.cc:5725-5752. Update membership
    // even when the computed style compares equal. Resolve the generated
    // parent after releasing the exclusive element borrow.
    fn DidStyleElement(
        &mut self,
        index: usize,
        cleared: bool,
        ensure: bool,
    ) -> Option<(usize, Persistent<ComputedStyle>)> {
        let kind = PseudoId::kPseudoIdOverscrollAreaParent;
        if cleared && self.GeneratedPseudoElement(index, kind).is_some() {
            self.SetOverscrollAreaParentStyle(index, None);
        }
        self.DisplayLockDidStyleSelf(index);
        if cleared || ensure {
            return None;
        }
        self.OverscrollDidStyleSelf(index);
        let pseudo = self.GeneratedPseudoElement(index, kind);
        if self.GetOverscrollContainer(index).is_none() {
            if pseudo.is_some() {
                self.SetOverscrollAreaParentStyle(index, None);
            }
            return None;
        }
        let parent = self
            .ResolvedStyleFor(index)
            .expect("overscroll area style")
            .computed_style_owner
            .clone();
        let pseudo = pseudo
            .unwrap_or_else(|| self.EnsureGeneratedPseudoElement(index, kind, parent.clone()));
        Some((pseudo, parent))
    }
    #[inline]
    fn SetOverscrollParent(&mut self, index: usize, style: Persistent<ComputedStyle>) {
        self.SetOverscrollAreaParentStyle(index, Some(style))
    }
}
impl IStyleDocumentOwner for DOM {
    #[inline]
    fn StyleCacheKeys(&self) -> StyleCacheKeys {
        IStyleDocumentOwner::StyleCacheKeys(self.GetDocument())
    }
    #[inline]
    fn StyleCacheAllocators(&self) -> super::StyleCacheAllocators<'_> {
        IStyleDocumentOwner::StyleCacheAllocators(self.GetDocument())
    }
    #[inline]
    fn StyleImageFor(&self, source: &str) -> super::StyleImageResource<'_> {
        IStyleDocumentOwner::StyleImageFor(self.GetDocument(), source)
    }
    #[inline]
    fn ResolvedStyleResourcesFor(&self, node: usize) -> &ResolvedStyleResources {
        IStyleDocumentOwner::ResolvedStyleResourcesFor(self.GetDocument(), node)
    }
    #[inline]
    fn CSSParserEnvironment(&self) -> super::CSSParserEnvironment<'_> {
        IStyleDocumentOwner::CSSParserEnvironment(self.GetDocument())
    }
    #[inline]
    fn RenderingReadyForAnimations(&self) -> bool {
        IStyleDocumentOwner::RenderingReadyForAnimations(self.GetDocument())
    }
    #[inline]
    fn NeedsLifecycleStyleUpdate(&self) -> bool {
        IStyleDocumentOwner::NeedsLifecycleStyleUpdate(self.GetDocument())
    }
    #[inline]
    fn SelectSourceFeatures(&self) -> DOMSelectSourceFeatures {
        IStyleDocumentOwner::SelectSourceFeatures(self.GetDocument())
    }
    #[inline]
    fn FocusForStyle(&self) -> super::StyleFocus {
        IStyleDocumentOwner::FocusForStyle(self.GetDocument())
    }
    #[inline]
    fn InvalidateAllStyles(&mut self) {
        IStyleDocumentOwner::InvalidateAllStyles(self.GetDocumentMut())
    }
    #[inline]
    fn InvalidateStylesForFontMetrics(&mut self) {
        IStyleDocumentOwner::InvalidateStylesForFontMetrics(self.GetDocumentMut())
    }
    #[inline]
    fn RecordScrollbarFontDependency(&mut self, index: usize) {
        IStyleDocumentOwner::RecordScrollbarFontDependency(self.GetDocumentMut(), index)
    }
    #[inline]
    fn SetViewportStyle(&mut self, style: Persistent<ComputedStyle>) {
        IStyleDocumentOwner::SetViewportStyle(self.GetDocumentMut(), style)
    }
    #[inline]
    fn FinishStyleUpdate(
        &mut self,
        stats: StyleUpdateStats,
        impact: StyleUpdateImpact,
        dependencies: Option<StyleDependencies>,
    ) {
        IStyleDocumentOwner::FinishStyleUpdate(self.GetDocumentMut(), stats, impact, dependencies)
    }
    #[inline]
    fn AppendStyleSheet(&mut self, sheet: CSSStyleSheet) {
        IStyleDocumentOwner::AppendStyleSheet(self.GetDocumentMut(), sheet)
    }
    #[inline]
    fn CommitCSSOMEdits(
        &mut self,
        materialize: &mut dyn FnMut(&CSSStyleSheet) -> Option<CSSStyleSheet>,
    ) {
        IStyleDocumentOwner::CommitCSSOMEdits(self.GetDocumentMut(), materialize)
    }
    #[inline]
    fn SetResolvedStyleResources(&mut self, index: usize, resources: ResolvedStyleResources) {
        IStyleDocumentOwner::SetResolvedStyleResources(self.GetDocumentMut(), index, resources)
    }
    #[inline]
    fn SetUserActionTargets(
        &mut self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>,
    ) {
        IStyleDocumentOwner::SetUserActionTargets(self.GetDocumentMut(), hover, active)
    }
    #[inline]
    // Blink Element::RecalcOwnStyle, element.cc:5725-5752. Update membership
    // even when the computed style compares equal. Resolve the generated
    // parent after releasing the exclusive element borrow.
    fn DidStyleElement(
        &mut self,
        index: usize,
        cleared: bool,
        ensure: bool,
    ) -> Option<(usize, Persistent<ComputedStyle>)> {
        IStyleDocumentOwner::DidStyleElement(self.GetDocumentMut(), index, cleared, ensure)
    }
    #[inline]
    fn SetOverscrollParent(&mut self, index: usize, style: Persistent<ComputedStyle>) {
        IStyleDocumentOwner::SetOverscrollParent(self.GetDocumentMut(), index, style)
    }
}
#[allow(unused_variables)]
impl<T: IStandaloneStyleDocument> IStyleDocumentOwner for T {
    fn StyleCacheKeys(&self) -> StyleCacheKeys {
        StyleCacheKeys {
            tree_version: self.Context().revision,
            ..Default::default()
        }
    }
    fn StyleCacheAllocators(&self) -> super::StyleCacheAllocators<'_> {
        super::StyleCacheAllocators {
            selectors: &self.Context().allocator,
            properties: &self.Context().allocator,
        }
    }
    fn StyleImageFor(&self, source: &str) -> super::StyleImageResource<'_> {
        super::StyleImageResource::Missing
    }
    fn ResolvedStyleResourcesFor(&self, node: usize) -> &ResolvedStyleResources {
        self.Context()
            .resources
            .get(&node)
            .unwrap_or(&self.Context().no_resources)
    }
    fn CSSParserEnvironment(&self) -> super::CSSParserEnvironment<'_> {
        self.Context().parser_environment()
    }
    fn RenderingReadyForAnimations(&self) -> bool {
        true
    }
    fn NeedsLifecycleStyleUpdate(&self) -> bool {
        false
    }
    fn SelectSourceFeatures(&self) -> DOMSelectSourceFeatures {
        Default::default()
    }
    fn FocusForStyle(&self) -> super::StyleFocus {
        Default::default()
    }
    fn InvalidateAllStyles(&mut self) {
        self.ContextMut().InvalidateAllStyles()
    }
    fn InvalidateStylesForFontMetrics(&mut self) {
        self.ContextMut().InvalidateAllStyles()
    }
    fn RecordScrollbarFontDependency(&mut self, index: usize) {}
    fn SetViewportStyle(&mut self, style: Persistent<ComputedStyle>) {
        self.ContextMut().viewport = Some(style);
    }
    fn FinishStyleUpdate(
        &mut self,
        stats: StyleUpdateStats,
        impact: StyleUpdateImpact,
        dependencies: Option<StyleDependencies>,
    ) {
        self.ContextMut()
            .changes
            .FinishStyleUpdate(stats, impact, dependencies)
    }
    fn AppendStyleSheet(&mut self, sheet: CSSStyleSheet) {
        let c = self.ContextMut();
        c.sheets.push(sheet);
        c.changes.sheet_revision += 1;
        c.changes.all_dirty = true;
    }
    fn CommitCSSOMEdits(
        &mut self,
        materialize: &mut dyn FnMut(&CSSStyleSheet) -> Option<CSSStyleSheet>,
    ) {
        let c = self.ContextMut();
        if c.pending {
            for sheet in &mut c.sheets {
                if let Some(next) = materialize(sheet) {
                    *sheet = next;
                }
            }
            c.pending = false;
            c.changes.sheet_revision += 1;
            c.changes.all_dirty = true;
        }
    }
    fn SetResolvedStyleResources(&mut self, index: usize, resources: ResolvedStyleResources) {
        self.ContextMut().resources.insert(index, resources);
    }
    fn SetUserActionTargets(
        &mut self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>,
    ) {
        let c = self.ContextMut();
        c.hover = hover;
        c.active = active;
    }
    // Blink Element::RecalcOwnStyle, element.cc:5725-5752. Update membership
    // even when the computed style compares equal. Resolve the generated
    // parent after releasing the exclusive element borrow.
    fn DidStyleElement(
        &mut self,
        index: usize,
        cleared: bool,
        ensure: bool,
    ) -> Option<(usize, Persistent<ComputedStyle>)> {
        None
    }
    fn SetOverscrollParent(&mut self, index: usize, style: Persistent<ComputedStyle>) {}
}

impl StyleDocumentContext {
    fn parser_environment(&self) -> super::CSSParserEnvironment<'_> {
        super::CSSParserEnvironment {
            policy: super::StylePolicy {
                has_window: false,
                secure: self.security.IsSecureContext(),
                opaque_origin: self.security.Origin().IsOpaque(),
                sanitize: false,
            },
            urls: super::StyleURLs {
                document: self.base.AsStr(),
                base: Some(&self.base),
                revision: 0,
            },
            lifetime: &self.lifetime,
            counter: &self.counter,
        }
    }
}
