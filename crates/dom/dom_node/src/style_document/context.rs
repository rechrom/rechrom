// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Single-scope HTML storage for embedders implementing the core tree contract.
use super::{ComputedStyleChange, StyleSheetUpdate};

use crate::document_base_url::DocumentURLValue;
use crate::persistent_document::*;
use cssom::CSSStyleSheet;
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle;
use memory_allocator::MemoryAllocator;
use std::{collections::BTreeMap, rc::Rc};

use crate::style_state::{StyleInputs, StyleResults, LayoutUpdates, PaintUpdates};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Per-host state, separate from the caller's tree and computed styles.
pub struct StyleDocumentContext {
    changes: StyleInputs,
    results: StyleResults,
    layout: LayoutUpdates,
    paint: PaintUpdates,
    pub sheets: Vec<CSSStyleSheet>,
    arena: u64,
    versions: super::StyleTreeVersions,
    caches: super::StyleCacheAllocators,
    pub(super) sheet_allocator: cssom::StyleSheetAllocators,
    pub(super) pending: bool,
    base: Rc<DocumentURLValue>,
    security: SecurityContext,
    pub settings: StyleSettings,
    pub has_media_elements: bool,
    pub has_fullscreen_elements: bool,
    lifetime: Arc<AtomicBool>,
    counter: Rc<style_values::css_use_counter::CSSUseCounter>,
    resources: BTreeMap<usize, ResolvedStyleResources>,
    pub(super) no_resources: ResolvedStyleResources,
    viewport: Option<Persistent<ComputedStyle>>,
    hover: Option<crate::Element>,
    active: Option<crate::Element>,
}

impl StyleDocumentContext {
    pub fn GetDirtyTraverser<'a>(
        &'a self,
        document: &'a dyn super::IStyleDocument,
    ) -> super::StyleDirtyTraverser<'a> {
        self.changes.DirtyTraverser(document)
    }

    pub fn ClearDirty(
        &mut self,
        stats: super::StyleUpdateStats,
        impact: super::StyleUpdateImpact,
        dependencies: Option<super::StyleDependencies>,
    ) {
        self.results.FinishStyleUpdate(
            &mut self.changes, &mut self.layout, &mut self.paint,
            stats, impact, dependencies,
        );
    }

    pub fn StyleSheets(&self, root: usize) -> super::StyleSheetCollection<'_> {
        super::StyleSheetCollection::new(root, self)
    }

    pub(super) fn info(&self, id: u64, node_count: usize) -> super::StyleDocumentInfo<'_> {
        super::StyleDocumentInfo {
            handle: crate::Node {
                arena_id: self.arena,
                node_id: id,
            },
            node_count,
            mode: CompatibilityMode::kNoQuirks,
            has_media_elements: self.has_media_elements,
            has_fullscreen_elements: self.has_fullscreen_elements,
            settings: &self.settings,
            versions: &self.versions,
            caches: &self.caches,
        }
    }

    pub fn InvalidateAllStyles(&mut self) {
        let version = self.versions.dom_tree_version.get_mut();
        *version = version.wrapping_add(1);
        self.changes.all_dirty = true;
    }

    /// Combine supplied control state with the current pointer targets.
    pub fn NodeView<'a>(
        &'a self,
        index: usize,
        node_count: usize,
        node: &'a super::StyleNodeData,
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
        if node.Type() == DOMNodeType::kDocument {
            return super::StyleNodeView::document_node(self, node, style, node_count, flags);
        }
        let resources = self.resources.get(&index).unwrap_or(&self.no_resources);
        super::StyleNodeView::new(node, style, flags, text, resources)
    }

    pub fn SetUserActionTargets(
        &mut self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>,
    ) {
        self.hover = hover;
        self.active = active;
    }

    pub fn UpdateSheets(&mut self, update: StyleSheetUpdate<'_>) {
        match update {
            StyleSheetUpdate::Parsed(sheets) => {
                if sheets.is_empty() {
                    return;
                }
                self.sheets.extend(sheets);
            }
            StyleSheetUpdate::LiveEdits(materialize) => {
                if !self.pending {
                    return;
                }
                for sheet in &mut self.sheets {
                    if let Some(next) = materialize(sheet) {
                        *sheet = next;
                    }
                }
                self.pending = false;
            }
        }
        self.changes.sheet_revision += 1;
        self.changes.all_dirty = true;
    }

    pub fn StoreStyle(
        &mut self,
        index: usize,
        slot: &mut Option<ResolvedNodeStyle>,
        change: ComputedStyleChange,
    ) {
        match change {
            ComputedStyleChange::Resolved(style, _) => *slot = Some(style),
            ComputedStyleChange::Clear => *slot = None,
            ComputedStyleChange::Retain => {}
            ComputedStyleChange::Viewport(style) => self.viewport = Some(style),
            ComputedStyleChange::Resources(resources) => {
                self.resources.insert(index, resources);
            }
            ComputedStyleChange::OverscrollParent(_) => {
                unreachable!("single-scope trees have no generated overscroll parents")
            }
        }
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
            results: Default::default(),
            layout: Default::default(),
            paint: Default::default(),
            sheets: vec![],
            arena: NEXT_ARENA_ID.fetch_add(1, Ordering::Relaxed),
            versions: super::StyleTreeVersions {
                dom_tree_version: std::cell::Cell::new(1),
                // Standalone trees do not maintain cross-pass selector epochs.
                collection_membership_revision: u64::MAX,
                selector_filter_generation: u64::MAX,
            },
            sheet_allocator: cssom::StyleSheetAllocators::new(allocator.child("StyleSheets")),
            caches: super::StyleCacheAllocators {
                selectors: allocator.clone(),
                properties: allocator,
            },
            pending: false,
            base: DocumentURLValue::Absolute("about:blank"),
            security: SecurityContext::NewInitial(Rc::new(SecurityOriginSchemeRegistry::default())),
            has_media_elements: false,
            has_fullscreen_elements: false,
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

impl StyleDocumentContext {
    pub(super) fn parser_environment(&self) -> super::CSSParserEnvironment<'_> {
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
