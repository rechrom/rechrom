// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Browser facilities used by style algorithms, grouped by owner. A native
//! arena and its owning DOM implement the same contracts. The latter lets a
//! frame lend its existing RefCell without a second allocation or proxy.
use super::IStyleDocument;
use crate::persistent_document::*;
use crate::{document_base_url::DocumentURLValue, Document, DOM};
use cssom::{CSSDeclaration, CSSStyleSheet};
use foundation::{Persistent, TextDirection};
use layout_style::style::{computed_style::ComputedStyle, computed_style_constants::PseudoId};
use memory_allocator::MemoryAllocator;
use std::{collections::BTreeMap, rc::Rc};
use style_parser::{css_value::ValueRef, property_parser::PropertyParseError};

/// Each entry declares a signature and the standalone behavior. An optional
/// arrow supplies the native implementation for operations whose signature
/// differs from the corresponding Document method.
/// Forward directly to the native arena, or to
/// its owner when the frame lends the DOM cell. No downcast or node copy.
macro_rules! service {
    ($name:ident { $(fn $method:ident($this:ident: $receiver:ty $(,$arg:ident: $ty:ty)* ) $(-> $ret:ty)? $(=> $body:block)? $plain:block)* }) => {
        pub trait $name {
            $(fn $method($this: $receiver, $($arg:$ty),*) $(-> $ret)?;)*
        }
        impl $name for Document {
            $(#[inline] fn $method($this: $receiver, $($arg:$ty),*) $(-> $ret)? { service!(@native $method($this, $($arg),*) $($body)?) })*
        }
        impl<T: IStandaloneStyleDocument> $name for T {
            $(#[allow(unused_variables)] fn $method($this: $receiver, $($arg:$ty),*) $(-> $ret)? $plain)*
        }
        impl $name for DOM {
            $(#[inline] fn $method($this: $receiver, $($arg:$ty),*) $(-> $ret)? {
                $name::$method($this.arena_for_style(), $($arg),*)
            })*
        }
    };
    (@native $method:ident($this:ident, $($arg:ident),*) $body:block) => { $body };
    (@native $method:ident($this:ident, $($arg:ident),*)) => { Document::$method($this, $($arg),*) };
}
trait ArenaForStyle {
    type Arena;
    fn arena_for_style(self) -> Self::Arena;
}
impl<'a> ArenaForStyle for &'a DOM {
    type Arena = &'a Document;
    fn arena_for_style(self) -> Self::Arena {
        self.GetDocument()
    }
}
impl<'a> ArenaForStyle for &'a mut DOM {
    type Arena = &'a mut Document;
    fn arena_for_style(self) -> Self::Arena {
        self.GetDocumentMut()
    }
}

pub trait IStyleDocumentHost:
    IStyleDocument
    + IStyleInvalidation
    + IStyleSheets
    + IStyleResources
    + IStyleControls
    + IStyleInteraction
    + IStyleTree
    + 'static
{
}
impl<
        T: IStyleDocument
            + IStyleInvalidation
            + IStyleSheets
            + IStyleResources
            + IStyleControls
            + IStyleInteraction
            + IStyleTree
            + 'static,
    > IStyleDocumentHost for T
{
}
pub type StyleDocument = dyn IStyleDocumentHost;

use super::{StyleRelation, StyleState, StyleUpdateImpact};
use crate::style_state::{ICounterStyleResolver, StyleUpdateStats};
use std::cell::RefCell;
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
    fn TextUTF16(&self, node: usize) -> &[u16];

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
    empty: BTreeMap<u64, Vec<CSSDeclaration>>,
    resources: BTreeMap<usize, ResolvedStyleResources>,
    no_resources: ResolvedStyleResources,
    flags: RefCell<BTreeMap<usize, StyleChangeType>>,
    invalid: RefCell<std::collections::BTreeSet<usize>>,
    descendants: RefCell<std::collections::BTreeSet<usize>>,
    viewport: Option<Persistent<ComputedStyle>>,
    hover: Option<crate::Element>,
    active: Option<crate::Element>,
}

impl StyleDocumentContext {
    /// Combine supplied control state with the current pointer targets.
    pub fn NodeView<'a>(
        &self,
        node: &'a DOMNode,
        style: Option<&'a ResolvedNodeStyle>,
        mut flags: super::StyleNodeFlags,
    ) -> super::StyleNodeView<'a> {
        use super::StyleNodeState::{Active, Hover};
        let matches = |e: crate::Element| e.ArenaId() == self.arena && e.Id() == node.Id();
        if self.hover.is_some_and(matches) {
            flags.Set(Hover, true);
        }
        if self.active.is_some_and(matches) {
            flags.Set(Active, true);
        }
        super::StyleNodeView::new(node, style, flags)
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
            empty: Default::default(),
            resources: Default::default(),
            no_resources: Default::default(),
            flags: Default::default(),
            invalid: Default::default(),
            descendants: Default::default(),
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

service! { IStyleInvalidation {
    fn SelectorFilterRevisions(self: &Self, index: usize) -> (u64, u64) {
        (self.DomTreeVersion(), self.DomTreeVersion())
    }

    fn ChildNeedsStyleInvalidation(self: &Self, node: usize) -> bool {
        self.Context().descendants.borrow().contains(&node)
    }

    fn ClearChildNeedsStyleInvalidation(self: &Self, node: usize) {
        self.Context().descendants.borrow_mut().remove(&node);
    }

    fn ClearNeedsStyleInvalidation(self: &Self, node: usize) {
        self.Context().invalid.borrow_mut().remove(&node);
    }

    fn CollectionMembershipKey(self: &Self) -> Option<(crate::Node, u64)> {
        None
    }

    fn DomTreeVersion(self: &Self) -> u64 {
        self.Context().revision
    }

    fn GetStyleChangeType(self: &Self, node: usize) -> StyleChangeType {
        self.Context()
            .flags
            .borrow()
            .get(&node)
            .copied()
            .unwrap_or_default()
    }

    fn InvalidateAllStyles(self: &mut Self) {
        let c = self.ContextMut();
        c.revision += 1;
        c.changes.all_dirty = true;
    }

    fn InvalidateStylesForFontMetrics(self: &mut Self) -> usize {
        self.InvalidateAllStyles();
        self.Len()
    }

    fn NeedsStyleInvalidation(self: &Self, node: usize) -> bool {
        self.Context().invalid.borrow().contains(&node)
    }

    fn ResourceInvalidatedStyleFor(self: &Self, node: usize) -> Option<&ResolvedNodeStyle> {
        None
    }

    fn SelectorFilterKey(self: &Self) -> Option<(crate::Node, u64)> {
        None
    }

    fn SetNeedsStyleInvalidation(self: &Self, node: usize) {
        self.Context().invalid.borrow_mut().insert(node);
        let mut p = self.Traverse(node, StyleRelation::FlatParent).First();
        while let Some(i) = p {
            self.Context().descendants.borrow_mut().insert(i);
            p = self.Traverse(i, StyleRelation::FlatParent).First();
        }
    }

    fn SetNeedsStyleRecalc(self: &Self, node: usize, change: StyleChangeType) {
        let change = change.max(self.GetStyleChangeType(node));
        self.Context().flags.borrow_mut().insert(node, change);
    }

    fn SetScrollbarPseudoElementStylesDependOnFontMetrics(
        self: &mut Self,
        node: usize,
        value: bool
    ) {
    }

    fn SetViewportStyle(
        self: &mut Self,
        style: foundation::Persistent<layout_style::style::computed_style::ComputedStyle>
    ) {
        self.ContextMut().viewport = Some(style);
    }

    fn FinishStyleUpdate(self: &mut Self, stats: StyleUpdateStats, impact: StyleUpdateImpact)
        => { self.StyleStateMut().FinishStyleUpdate(stats,impact) }
        { self.ContextMut().changes.FinishStyleUpdate(stats,impact) }
    fn ConsumeFontUpdate(self: &mut Self)
        => { self.StyleStateMut().fonts_need_update = false; }
        { self.ContextMut().changes.fonts_need_update = false; }
    fn PublishStyleDependencies(self: &mut Self, counters: Option<Rc<dyn ICounterStyleResolver>>, reattach: std::collections::HashSet<u64>)
        => {
            let state = self.StyleStateMut();
            state.counter_styles = counters;
            state.layout_reattach_nodes.extend(reattach);
        }
        {
            let state = &mut self.ContextMut().changes;
            state.counter_styles = counters;
            state.layout_reattach_nodes.extend(reattach);
        }
    fn TakeStyleChanges(self: &Self, visit: &mut dyn FnMut(usize, StyleChangeType)) {
        let flags = std::mem::take(&mut *self.Context().flags.borrow_mut());
        for (i, c) in flags {
            visit(i, c)
        }
    }
}}

service! { IStyleSheets {
    fn AnimationPropertyFlags(self: &Self, node: u64) -> (bool, bool) {
        (false, false)
    }

    fn ActiveTreeScopes(self: &Self) -> Vec<usize> {
        vec![self.Root()]
    }

    fn AdoptedStyleSheetImplicitScopeTrigger(
        self: &Self,
        identity: u64,
        scope: usize
    ) -> Option<usize> {
        None
    }

    fn AllStyleSheets(self: &Self, owner_document: Option<crate::Node>) -> &[CSSStyleSheet] => { Document::StyleSheets(self, owner_document) }
        { &self.Context().sheets }
    fn AnimationStyles(self: &Self, node: u64) -> &BTreeMap<u64, Vec<CSSDeclaration>> {
        &self.Context().empty
    }

    fn AppendStyleSheet(self: &mut Self, sheet: CSSStyleSheet) {
        let c = self.ContextMut();
        c.sheets.push(sheet);
        c.changes.sheet_revision += 1;
        c.changes.all_dirty = true;
    }

    fn CommitCSSOMEdits(
        self: &mut Self,
        materialize: &mut dyn FnMut(&CSSStyleSheet) -> Option<CSSStyleSheet>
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

    fn HasPendingCSSOMEdits(self: &Self) -> bool {
        self.Context().pending
    }

    fn IsStyleSheetAdoptedByTreeScope(self: &Self, identity: u64, scope: usize) -> bool {
        false
    }

    fn NeedsStyleSheetParsing(self: &Self, node_id: u64) -> bool {
        false
    }

    fn StyleSheetAllocators(self: &Self) -> &cssom::StyleSheetAllocators {
        &self.Context().sheet_allocator
    }

    fn StyleTreeScope(self: &Self, root: usize) -> Option<Rc<Persistent<style_values::TreeScope>>> {
        None
    }

    fn StyleTreeScopeRoot(self: &Self, scope: Option<&style_values::TreeScope>) -> Option<usize> {
        Some(self.Root())
    }

    fn TransitionStyles(self: &Self, node: u64) -> &BTreeMap<u64, Vec<CSSDeclaration>> {
        &self.Context().empty
    }

    fn VisitVTTStyleSheets(
        self: &Self,
        node: usize,
        visitor: &mut dyn FnMut(&Rc<cssom::CSSStyleSheet>)
    ) {
    }
}}

service! { IStyleResources {
    fn StyleSettings(self: &Self) -> &StyleSettings {
        &self.Context().settings
    }
    fn StyleImageFor(self: &Self, source: &str) -> super::StyleImageResource<'_> {
        super::StyleImageResource::Missing
    }
    fn StyleCacheAllocators(self: &Self) -> super::StyleCacheAllocators<'_>
        => { super::StyleCacheAllocators {
            selectors: self.SelectorCacheAllocator(),
            properties: self.MatchedPropertiesAllocator(),
        } }
        { super::StyleCacheAllocators {
            selectors: &self.Context().allocator,
            properties: &self.Context().allocator,
        } }
    fn StylePolicy(self: &Self) -> super::StylePolicy
        => { super::StylePolicy {
            has_window: self.HasDOMWindow(),
            secure: self.SecurityContext().IsSecureContext(),
            opaque_origin: self.SecurityContext().Origin().IsOpaque(),
            sanitize: self.IsForMarkupSanitization(),
        } }
        { super::StylePolicy {
            has_window: false,
            secure: self.Context().security.IsSecureContext(),
            opaque_origin: self.Context().security.Origin().IsOpaque(),
            sanitize: false,
        } }
    fn StyleURLs(self: &Self) -> super::StyleURLs<'_>
        => { super::StyleURLs {
            document: self.DocumentURL(),
            base: self.base_url.base.as_deref(),
            revision: self.BaseURLRevision(),
        } }
        { super::StyleURLs {
            document: self.Context().base.AsStr(),
            base: Some(&self.Context().base),
            revision: 0,
        } }

    fn RenderingReadyForAnimations(self: &Self) -> bool
        => { self.RenderingHasBegun() || self.GetRenderBlockingResourceManager().is_none() }
        { true }
    fn BackgroundAttributeImage(
        self: &Self,
        element: usize
    ) -> Result<Option<ValueRef>, PropertyParseError> {
        Ok(None)
    }

    fn CSSUseCounter(self: &Self) -> Rc<style_values::css_use_counter::CSSUseCounter> {
        self.Context().counter.clone()
    }


    fn NeedsLifecycleStyleUpdate(self: &Self) -> bool => { self.Lifecycle().GetState() < crate::document_lifecycle::LifecycleState::StyleClean }
        { false }
    fn NativeExecutionContextLifetime(
        self: &Self
    ) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
        self.Context().lifetime.clone()
    }

    fn NeedsSVGUseInstanceUpdate(self: &Self) -> bool {
        false
    }

    fn ResolvedStyleResourcesFor(self: &Self, node: usize) -> &ResolvedStyleResources {
        self.Context()
            .resources
            .get(&node)
            .unwrap_or(&self.Context().no_resources)
    }

    fn VisitSVGInstanceElements(self: &Self, visit: &mut dyn FnMut(usize)) => { self.SVGInstanceElements().for_each(visit) }
        {}
    fn SVGResourceScope(
        self: &Self,
        index: usize
    ) -> layout_style::style::reference_clip_path_operation::SvgClipResourceScope {
        layout_style::style::reference_clip_path_operation::SvgClipResourceScope {
            document_id: self.ArenaId(),
            tree_scope_id: self.RootHandle().Id(),
        }
    }

    fn SetResolvedStyleResources(self: &mut Self, node: usize, resources: ResolvedStyleResources) {
        self.ContextMut().resources.insert(node, resources);
    }

}}

service! { IStyleControls {
    fn AdjustInputImageStyle(
        self: &Self,
        element: usize,
        style: Persistent<ComputedStyle>
    ) -> Persistent<ComputedStyle> {
        style
    }

    fn DataListSupportsBaseAppearance(
        self: &Self,
        node: usize,
        appearance: foundation::AppearanceValue
    ) -> bool {
        false
    }

    fn DateTimeEditCustomStyle(
        self: &Self,
        node: usize,
        original: &ComputedStyle,
        metrics: &dyn DateTimeCustomStyleTextMetrics,
        device_pixel_ratio: f32
    ) -> Result<Option<Persistent<ComputedStyle>>, DateTimeCustomStyleError> {
        Ok(None)
    }

    fn SelectOptionStyleOwner(
        self: &Self,
        select: usize
    ) -> layout_style::style::menu_list_inner_style::MenuListOptionStyleOwner {
        Default::default()
    }

    fn SelectPickerShouldStoreComputedStyle(
        self: &Self,
        node: usize,
        style: &layout_style::style::computed_style::ComputedStyle
    ) -> Option<bool> {
        None
    }

    fn SelectSourceFeatures(self: &Self) -> DOMSelectSourceFeatures {
        Default::default()
    }

    fn SelectSupportsBaseAppearance(
        self: &Self,
        select: usize,
        appearance: foundation::AppearanceValue
    ) -> bool {
        false
    }

    fn SelectUAPart(self: &Self, node: usize) -> Option<(usize, DOMSelectUAPartKind)> {
        None
    }

}}

service! { IStyleInteraction {
    fn FocusForStyle(self: &Self) -> super::StyleFocus {
        Default::default()
    }

    fn AdjustStyleForDisplayLock(
        self: &Self,
        element: usize,
        style: Persistent<ComputedStyle>,
        has_scroller_ancestor: bool
    ) -> Persistent<ComputedStyle> {
        style
    }

    fn DisplayLockDidStyleSelf(self: &Self, element: usize) {}

    fn VisitFocusedUserActionElements(self: &Self, visit: &mut dyn FnMut(usize)) => { self.FocusedUserActionElements().for_each(visit) }
        {}
    fn OverscrollDidStyleSelf(self: &mut Self, node: usize) {}

    fn SetOverscrollAreaParentStyle(
        self: &mut Self,
        area: usize,
        style: Option<Persistent<ComputedStyle>>
    ) {
    }

    fn SetUserActionTargets(
        self: &mut Self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>
    ) {
        let c = self.ContextMut();
        c.hover = hover;
        c.active = active;
    }
}}

service! { IStyleTree {
    fn ArenaId(self: &Self) -> u64 {
        self.Context().arena
    }

    fn CachedDirectionality(self: &Self, element: usize) -> TextDirection {
        TextDirection::kLtr
    }

    fn CharacterDataUTF16Slice(self: &Self, node: usize) -> &[u16] {
        self.TextUTF16(node)
    }

    fn CustomElementState(
        self: &Self,
        element: usize
    ) -> crate::custom_elements::CustomElementState {
        crate::custom_elements::CustomElementState::Uncustomized
    }

    fn DirectionalityPresentationalHint(self: &Self, element: usize) -> Option<TextDirection> {
        None
    }

    fn DocumentType(self: &Self, document: usize) -> DOMDocumentType {
        DOMDocumentType::kHTML
    }

    fn ElementHandle(self: &Self, index: usize) -> Option<crate::Element> {
        (self.Query(index).node.Type() == DOMNodeType::kElement)
            .then(|| crate::Element(self.NodeHandle(index)))
    }

    fn ElementInternalsHasState(self: &Self, element: usize, state: &str) -> bool {
        false
    }

    fn ElementsByIdInTreeScope(self: &Self, scope: usize, id: &str) -> Vec<usize> {
        (0..self.Len())
            .filter(|&i| {
                self.Query(i)
                    .node
                    .FindAttribute("id")
                    .is_some_and(|a| a.value == id)
            })
            .collect()
    }

    fn EnsureGeneratedPseudoElement(self: &mut Self, parent: usize, kind: PseudoId, style: Persistent<ComputedStyle>) -> Option<usize> => { Some(Document::EnsureGeneratedPseudoElement(self, parent, kind, style)) }
        { None }
    fn FindElementByIdInTreeScope(self: &Self, element: usize, id: &str) -> Option<usize> {
        self.ElementsByIdInTreeScope(self.Root(), id)
            .first()
            .copied()
    }

    fn FindNodeById(self: &Self, id: u64) -> Option<usize> {
        self.IndexForId(id)
    }

    fn GeneratedPseudoElement(self: &Self, parent: usize, kind: PseudoId) -> Option<usize> {
        None
    }

    fn GetCompatibilityMode(self: &Self) -> CompatibilityMode {
        CompatibilityMode::kNoQuirks
    }

    fn GetElementAttributeResolvingReferenceTarget(
        self: &Self,
        element: usize,
        name: &str
    ) -> Option<usize> {
        None
    }

    fn IsConnectedToDocument(self: &Self, node: usize) -> bool {
        node < self.Len()
    }

    fn IsInHTMLDocument(self: &Self, node: usize) -> bool {
        true
    }

    fn IsInTreeScope(self: &Self, node: usize) -> bool {
        node < self.Len()
    }

    fn NodeCount(self: &Self) -> usize {
        self.Len()
    }

    fn NodeHandle(self: &Self, node: usize) -> crate::Node {
        crate::Node {
            arena_id: self.ArenaId(),
            node_id: self.Query(node).node.Id(),
        }
    }

    fn PartNamesMap(self: &Self, element: usize) -> Option<&DOMPartNamesMap> {
        None
    }

    fn PseudoElementFacts(self: &Self, node: usize) -> Option<DOMPseudoElementFacts> {
        None
    }

    fn RootHandle(self: &Self) -> crate::Node {
        self.NodeHandle(self.Root())
    }

    fn ShadowPseudoId(self: &Self, element: usize) -> Option<&str> {
        None
    }

    fn ShadowRootMode(self: &Self, root: usize) -> Option<DOMShadowRootMode> {
        None
    }

    fn TreeScopeContainsMultipleElementsWithId(self: &Self, scope: usize, id: &str) -> bool {
        self.ElementsByIdInTreeScope(scope, id).len() > 1
    }

    fn UAShadowPseudoElement(self: &Self, element: usize, pseudo_id: &str) -> Option<usize> {
        None
    }

    fn UltimateOriginatingElement(self: &Self, element: usize) -> usize {
        element
    }
}}
