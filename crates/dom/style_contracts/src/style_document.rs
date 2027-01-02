// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Borrowed inputs and element publication for a style pass. Indices belong
//! to the current document. Keep handles, not indices, across documents.

use crate::style_state::StyleUpdateImpact;
pub use crate::style_state::{DirtyType, ICounterStyleResolver, StyleChanges};
use crate::values::ResolvedNodeStyle;
use crate::values::ResolvedStyleResources;
pub use crate::values::StyleDirtyFlags;
pub type CounterStyles = Option<std::rc::Rc<dyn ICounterStyleResolver>>;
pub use crate::style_state::{StyleDirtyNode, StyleDirtyTraverser};
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle;

pub type StyleDocument = dyn IStyleDocument;

#[derive(Clone, Copy)]
pub enum ImageFallbackPart {
    Image { input: bool, fallback: bool },
    Container,
    Icon,
}

/// External changes that can invalidate matching before a traversal starts.
pub enum StyleInvalidationScope {
    All,
    FontMetrics,
}

/// Synchronize the author collection before selecting active sheets.
pub enum StyleSheetUpdate<'a> {
    Parsed(Vec<cssom::CSSStyleSheet>),
    LiveEdits(&'a mut dyn FnMut(&cssom::CSSStyleSheet) -> Option<cssom::CSSStyleSheet>),
}

/// A computed style or a change to one of its retained parts. Retaining the
/// old style still completes element recalc (display lock and overscroll).
pub enum ComputedStyleChange {
    Resolved {
        style: ResolvedNodeStyle,
        impact: StyleUpdateImpact,
        reattach: bool,
    },
    Ensured(ResolvedNodeStyle),
    Retain {
        ensure: bool,
    },
    Clear,
    Viewport(Persistent<ComputedStyle>),
    OverscrollParent(Persistent<ComputedStyle>),
    Resources(ResolvedStyleResources),
}

mod sheets;
pub use sheets::{IStyleSheetSource, StyleSheetCollection};

/// The canonical DOM counters. Exhaustion permanently disables cache reuse.
#[derive(Default)]
pub struct StyleTreeVersions {
    pub dom_tree_version: std::cell::Cell<u64>,
    pub collection_membership_revision: u64,
    pub selector_filter_generation: u64,
}

impl StyleTreeVersions {
    pub fn membership(&self, root: crate::Node) -> Option<(crate::Node, u64)> {
        (self.collection_membership_revision != u64::MAX)
            .then_some((root, self.collection_membership_revision))
    }

    pub fn filter(&self, root: crate::Node) -> Option<(crate::Node, u64)> {
        (self.collection_membership_revision != u64::MAX
            && self.selector_filter_generation != u64::MAX)
            .then_some((root, self.selector_filter_generation))
    }
}

/// Identity and document settings shared by every element of the tree.
#[derive(Clone, Copy)]
pub struct StyleDocumentInfo<'a> {
    pub handle: crate::Node,
    pub node_count: usize,
    pub has_media_elements: bool,
    pub has_fullscreen_elements: bool,
    pub mode: crate::values::CompatibilityMode,
    pub settings: &'a crate::values::StyleSettings,
    pub caches: &'a StyleCacheAllocators,
    versions: &'a StyleTreeVersions,
}

impl<'a> StyleDocumentInfo<'a> {
    pub fn new(
        handle: crate::Node,
        node_count: usize,
        has_media_elements: bool,
        has_fullscreen_elements: bool,
        mode: crate::values::CompatibilityMode,
        settings: &'a crate::values::StyleSettings,
        caches: &'a StyleCacheAllocators,
        versions: &'a StyleTreeVersions,
    ) -> Self {
        Self {
            handle,
            node_count,
            has_media_elements,
            has_fullscreen_elements,
            mode,
            settings,
            caches,
            versions,
        }
    }

    pub fn DomTreeVersion(&self) -> u64 {
        self.versions.dom_tree_version.get()
    }

    pub fn CollectionMembershipKey(&self) -> Option<(crate::Node, u64)> {
        self.versions.membership(self.handle)
    }

    pub fn SelectorFilterKey(&self) -> Option<(crate::Node, u64)> {
        self.versions.filter(self.handle)
    }
}

/// One contract for the whole pass. Root and Traverse return only indices.
/// Query the document node for compatibility mode, identity and settings.
/// Borrowing StyleSheets does not enumerate the active collection.
pub trait IStyleDocument {
    fn GetDirtyTraverser(&self) -> StyleDirtyTraverser<'_>;
    fn DirtyFlags(&self, index: usize) -> &StyleDirtyFlags;
    fn RecordScrollbarFontDependency(&mut self, index: usize);
    /// These two updates touch element-local state during a shared matching
    /// pass. Hosts without native pickers or display locks have no such state.
    fn RecordPickerAppearance(&self, _select: usize, _is_base: bool) {}
    fn UpdateDisplayLock(
        &self,
        _index: usize,
        _visibility: style_values::EContentVisibility,
        _has_scroller: bool,
    ) -> bool {
        false
    }
    fn InvalidateStyle(&mut self, cause: StyleInvalidationScope);
    fn SetUserActionTargets(
        &mut self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>,
    );
    /// Node marks and document notifications have independent lifetimes.
    fn ClearDirty(&mut self, index: usize, kind: DirtyType);
    fn SetCounterStyles(&mut self, counters: CounterStyles);
    fn StyleSheets(&self) -> StyleSheetCollection<'_>;
    fn SetStyleSheet(&mut self, update: StyleSheetUpdate<'_>);
    fn Root(&self) -> usize;
    fn Traverse(&self, index: usize, relation: StyleRelation<'_>) -> StyleNodes<'_>;
    fn Query(&self, index: usize) -> StyleNodeView<'_>;
    fn SetComputedStyle(
        &mut self,
        index: usize,
        change: ComputedStyleChange,
    ) -> Option<(usize, Persistent<ComputedStyle>)>;
}

/// DOM relatives and distribution edges are separate. A selector walks DOM
/// siblings even when style inheritance follows a slot or shadow host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleRelation<'a> {
    NodeId(u64),
    FirstWithId(&'a str),
    AllWithId(&'a str),
    Parent,
    Children,
    PreviousSibling,
    NextSibling,
    ShadowRoot,
    ShadowHost,
    TreeScopeRoot,
    /// Document root followed by the connected shadow roots in arena order.
    ActiveTreeScopes,
    /// Inheritance parent after distribution. A host without shadow DOM
    /// returns the same edge as Parent.
    FlatParent,
    /// LayoutTreeBuilderTraversal includes generated pseudo-elements.
    LayoutParent,
    LayoutFirstChild,
    LayoutLastChild,
    LayoutNextSibling,
    FlattenedAssignedNodes,
    AssignedSlot,
    AssignedNodes,
    /// Retained element relationships, including UA control parts. Hosts
    /// without these elements return an empty edge.
    CorrespondingSVGElement,
    VTTOriginatingElement,
    FocusedElements,
    SVGInstances,
    ActiveModalDialog,
    FullscreenElement,
    InterestInvoker,
    PopoverInvoker,
    MenuOwner,
    MenuItems,
    GeneratedPseudo(layout_style::style::computed_style_constants::PseudoId),
    InputPlaceholder,
    InterestTarget,
    UltimateOriginatingElement,
    ActiveOption,
    OptionOwnerDataList,
    OptionOwnerSelect,
    SelectPartOwner,
    SelectSlottedButton,
    SearchCancelButtonHost,
    TextControlEditingViewportHost,
    TextControlInnerEditorHost,
    TextFieldSpinButtonHost,
    SelectedScrollMarker,
    ScrollMarkerGroupOwner,
    MenuItemInvokedSubmenu,
}

/// A sparse registry can be empty even on a large page. Only nonempty
/// streams require an erased cursor. No node list is copied.
pub type StyleNodeCursor<'a> = Option<Box<dyn Iterator<Item = usize> + 'a>>;
// Kept: Document sparse node registries, impl in dom_node
pub trait IStyleNodeRegistry {
    fn Focused(&self) -> StyleNodeCursor<'_>;
    fn Instances(&self) -> StyleNodeCursor<'_>;
}

/// Read sparse registries in place. Only an explicit request for a
/// contiguous slice materializes IDs. Ordinary edges stay slice-sized.
pub struct IndexedStyleNodes<'a> {
    document: &'a dyn IStyleNodeRegistry,
    materialized: std::cell::OnceCell<Box<[usize]>>,
}

impl<'a> IndexedStyleNodes<'a> {
    pub fn new(document: &'a dyn IStyleNodeRegistry) -> Self {
        Self {
            document,
            materialized: Default::default(),
        }
    }
}

pub enum StyleNodes<'a> {
    Single(Option<usize>),
    Children(&'a [usize]),
    Owned(Vec<usize>),
    Focused(IndexedStyleNodes<'a>),
    SVGInstances(IndexedStyleNodes<'a>),
}

impl<'a> StyleNodes<'a> {
    pub fn Iter(&self) -> impl Iterator<Item = usize> + '_ {
        let (slice, cursor) = match self {
            Self::Focused(nodes) => (&[][..], nodes.document.Focused()),
            Self::SVGInstances(nodes) => (&[][..], nodes.document.Instances()),
            _ => (self.AsSlice(), None),
        };
        slice.iter().copied().chain(cursor.into_iter().flatten())
    }

    #[inline]
    pub fn AsSlice(&self) -> &[usize] {
        match self {
            Self::Single(node) => node.as_slice(),
            Self::Children(nodes) => nodes,
            Self::Owned(nodes) => nodes,
            Self::Focused(nodes) | Self::SVGInstances(nodes) => {
                nodes.materialized.get_or_init(|| self.Iter().collect())
            }
        }
    }

    #[inline]
    pub fn IntoVec(self) -> Vec<usize> {
        match self {
            Self::Owned(nodes) => nodes,
            Self::Single(node) => node.into_iter().collect(),
            Self::Children(nodes) => nodes.to_vec(),
            Self::Focused(_) | Self::SVGInstances(_) => self.Iter().collect(),
        }
    }

    #[inline]
    pub fn First(&self) -> Option<usize> {
        match self {
            Self::Focused(nodes) => nodes.document.Focused()?.next(),
            Self::SVGInstances(nodes) => nodes.document.Instances()?.next(),
            _ => self.AsSlice().first().copied(),
        }
    }
}

mod node;
pub use node::{
    IStyleNode, IStyleNodeState, StyleNode, StyleNodeData, StyleNodeFlags, StyleNodeState,
    StyleNodeView, StyleSamples,
};

mod resources;
pub use resources::*;
mod context;
pub use context::StyleDocumentContext;

// Shared projections of the borrowed tree. None of these require a
// separate host implementation or another entry in the document vtable.
impl dyn IStyleDocument {
    #[inline]
    pub fn FindNodeById(&self, id: u64) -> Option<usize> {
        self.Traverse(self.Root(), StyleRelation::NodeId(id))
            .First()
    }

    #[inline]
    pub fn NodeHandle(&self, index: usize) -> crate::Node {
        self.Query(index).handle(self)
    }

    #[inline]
    pub fn ElementHandle(&self, index: usize) -> Option<crate::Element> {
        let view = self.Query(index);
        (view.node.Type() == crate::DOMNodeType::kElement)
            .then(|| crate::Element(view.handle(self)))
    }

    pub fn StyleTreeScopeRoot(&self, scope: Option<&style_values::TreeScope>) -> Option<usize> {
        let Some(scope) = scope else {
            return Some(self.Root());
        };
        crate::Node {
            arena_id: scope.arena_id,
            node_id: scope.node_id,
        }
        .StyleIndex(self)
    }

    pub fn DocumentElement(&self) -> Option<usize> {
        self.Traverse(self.Root(), StyleRelation::Children)
            .AsSlice()
            .iter()
            .copied()
            .find(|&i| self.Query(i).node.Type() == crate::values::DOMNodeType::kElement)
    }

    pub fn FirstBodyElement(&self) -> Option<usize> {
        let html = self.DocumentElement()?;
        if !self.Query(html).node.IsHTMLElement("html") {
            return None;
        }
        self.Traverse(html, StyleRelation::Children)
            .AsSlice()
            .iter()
            .copied()
            .find(|&i| self.Query(i).node.IsHTMLElement("body"))
    }

    #[inline]
    pub fn TreeScopeRoot(&self, node: usize) -> usize {
        self.Traverse(node, StyleRelation::TreeScopeRoot)
            .First()
            .unwrap_or_else(|| self.Root())
    }

    pub fn OwnerShadowHost(&self, node: usize) -> Option<usize> {
        self.Traverse(self.TreeScopeRoot(node), StyleRelation::ShadowHost)
            .First()
    }

    pub fn ContainingShadowRoot(&self, node: usize) -> Option<usize> {
        let scope = self.TreeScopeRoot(node);
        self.Traverse(scope, StyleRelation::ShadowHost)
            .First()
            .map(|_| scope)
    }

    pub fn IsInShadowTree(&self, node: usize) -> bool {
        self.ContainingShadowRoot(node).is_some()
    }

    pub fn ParentOrShadowHostElement(&self, node: usize) -> Option<usize> {
        let parent = self.Traverse(node, StyleRelation::Parent).First();
        if let Some(i) = parent {
            if self.Query(i).node.Type() == crate::values::DOMNodeType::kElement {
                return Some(i);
            }
        }
        self.Traverse(parent.unwrap_or(node), StyleRelation::ShadowHost)
            .First()
    }

    pub fn FlatTreeParentElement(&self, node: usize) -> Option<usize> {
        self.Traverse(node, StyleRelation::FlatParent)
            .First()
            .filter(|&i| self.Query(i).node.Type() == crate::values::DOMNodeType::kElement)
    }
}
