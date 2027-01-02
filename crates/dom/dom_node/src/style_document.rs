// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Borrowed inputs and element publication for a style pass. Indices belong
//! to the current document. Keep handles, not indices, across documents.

use crate::persistent_document::ResolvedNodeStyle;
use crate::persistent_document::ResolvedStyleResources;
pub use crate::persistent_document::StyleDirtyFlags;
use crate::style_state::StyleUpdateImpact;
pub use crate::style_state::{DirtyType, ICounterStyleResolver, StyleChanges};
pub type CounterStyles = Option<std::rc::Rc<dyn ICounterStyleResolver>>;
pub use crate::style_state::{StyleDirtyNode, StyleDirtyTraverser};
use crate::Document;
use foundation::Persistent;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style_constants::PseudoId;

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
    Retain { ensure: bool },
    Clear,
    Viewport(Persistent<ComputedStyle>),
    OverscrollParent(Persistent<ComputedStyle>),
    Resources(ResolvedStyleResources),
}

mod sheets;
pub use sheets::StyleSheetCollection;

/// The canonical DOM counters. Exhaustion permanently disables cache reuse.
#[derive(Default)]
pub(crate) struct StyleTreeVersions {
    pub(crate) dom_tree_version: std::cell::Cell<u64>,
    pub(crate) collection_membership_revision: u64,
    pub(crate) selector_filter_generation: u64,
}

impl StyleTreeVersions {
    pub(crate) fn membership(&self, root: crate::Node) -> Option<(crate::Node, u64)> {
        (self.collection_membership_revision != u64::MAX)
            .then_some((root, self.collection_membership_revision))
    }

    pub(crate) fn filter(&self, root: crate::Node) -> Option<(crate::Node, u64)> {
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
    pub mode: crate::persistent_document::CompatibilityMode,
    pub settings: &'a crate::persistent_document::StyleSettings,
    pub caches: &'a StyleCacheAllocators,
    versions: &'a StyleTreeVersions,
}

impl StyleDocumentInfo<'_> {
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

/// Read sparse registries in place. Only an explicit request for a
/// contiguous slice materializes IDs. Ordinary edges stay slice-sized.
pub struct IndexedStyleNodes<'a> {
    document: &'a Document,
    materialized: std::cell::OnceCell<Box<[usize]>>,
}

impl<'a> IndexedStyleNodes<'a> {
    fn new(document: &'a Document) -> Self {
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
        let (slice, focused, svg) = match self {
            Self::Focused(nodes) => (&[][..], Some(nodes.document), None),
            Self::SVGInstances(nodes) => (&[][..], None, Some(nodes.document)),
            _ => (self.AsSlice(), None, None),
        };
        slice
            .iter()
            .copied()
            .chain(
                focused
                    .into_iter()
                    .flat_map(Document::FocusedUserActionElements),
            )
            .chain(svg.into_iter().flat_map(Document::SVGInstanceElements))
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
            Self::Focused(nodes) => nodes.document.FocusedUserActionElements().next(),
            Self::SVGInstances(nodes) => nodes.document.SVGInstanceElements().next(),
            _ => self.AsSlice().first().copied(),
        }
    }
}

mod node;
pub use node::{StyleNode, StyleNodeData, StyleNodeFlags, StyleNodeState, StyleNodeView};

impl IStyleDocument for Document {
    fn RecordPickerAppearance(&self, select: usize, is_base: bool) {
        Document::RecordPickerAppearance(self, select, is_base)
    }
    fn UpdateDisplayLock(
        &self,
        index: usize,
        visibility: style_values::EContentVisibility,
        has_scroller: bool,
    ) -> bool {
        self.UpdateDisplayLockForStyle(index, visibility, has_scroller)
    }

    #[inline]
    fn DirtyFlags(&self, index: usize) -> &StyleDirtyFlags {
        &self.Node(index).style_flags
    }

    fn RecordScrollbarFontDependency(&mut self, index: usize) {
        self.SetScrollbarPseudoElementStylesDependOnFontMetrics(index, true);
    }

    #[inline]
    fn GetDirtyTraverser(&self) -> StyleDirtyTraverser<'_> {
        self.StyleDirtyTraverser()
    }

    fn InvalidateStyle(&mut self, cause: StyleInvalidationScope) {
        match cause {
            StyleInvalidationScope::All => self.InvalidateAllStyles(),
            StyleInvalidationScope::FontMetrics => {
                self.InvalidateStylesForFontMetrics();
            }
        }
    }

    fn SetUserActionTargets(
        &mut self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>,
    ) {
        Document::SetUserActionTargets(self, hover, active);
    }

    fn ClearDirty(&mut self, index: usize, kind: DirtyType) {
        match kind {
            DirtyType::StyleChanges(revision) => {
                assert_eq!(index, self.Root());
                self.AcknowledgeStyleChanges(revision);
            }
            _ => self.DirtyFlags(index).Clear(kind),
        }
    }

    fn SetCounterStyles(&mut self, counters: CounterStyles) {
        self.PublishCounterStyles(counters);
    }

    fn SetStyleSheet(&mut self, update: StyleSheetUpdate<'_>) {
        match update {
            StyleSheetUpdate::Parsed(sheets) => {
                for sheet in sheets {
                    self.AppendStyleSheet(sheet);
                }
            }
            StyleSheetUpdate::LiveEdits(materialize) => self.CommitCSSOMEdits(materialize),
        }
    }

    fn StyleSheets(&self) -> StyleSheetCollection<'_> {
        StyleSheetCollection::from_document(self)
    }

    #[inline]
    fn Root(&self) -> usize {
        Document::Root(self)
    }

    #[inline]
    fn Traverse(&self, index: usize, relation: StyleRelation<'_>) -> StyleNodes<'_> {
        use StyleRelation::*;
        StyleNodes::Single(match relation {
            NodeId(id) => self.FindNodeById(id),
            FirstWithId(id) => self.FindElementByIdInTreeScope(index, id),
            AllWithId(id) => return StyleNodes::Owned(self.ElementsByIdInTreeScope(index, id)),
            Parent => self.Node(index).Parent(),
            Children => return StyleNodes::Children(self.Node(index).Children()),
            PreviousSibling => self.Node(index).PreviousSibling(),
            NextSibling => self.Node(index).NextSibling(),
            ShadowRoot => self.ShadowRoot(index),
            ShadowHost => self.ShadowHost(index),
            TreeScopeRoot => Some(self.TreeScopeRoot(index)),
            ActiveTreeScopes if index == self.Root() => {
                return StyleNodes::Owned(self.ActiveTreeScopes())
            }
            ActiveTreeScopes => None,
            FlatParent => self.FlatTreeParent(index),
            LayoutParent => self.LayoutTreeBuilderTraversalParent(index),
            LayoutFirstChild => self.LayoutTreeBuilderFirstChild(index),
            LayoutLastChild => self.LayoutTreeBuilderLastChild(index),
            LayoutNextSibling => self.LayoutTreeBuilderNextSibling(index),
            FlattenedAssignedNodes => return StyleNodes::Owned(self.FlattenedAssignedNodes(index)),
            AssignedSlot => self.AssignedSlot(index),
            CorrespondingSVGElement => self.CorrespondingSVGElement(index),
            VTTOriginatingElement => self.VTTOriginatingElementForStyle(),
            FocusedElements if index == self.Root() => {
                return StyleNodes::Focused(IndexedStyleNodes::new(self))
            }
            SVGInstances if index == self.Root() => {
                return StyleNodes::SVGInstances(IndexedStyleNodes::new(self))
            }
            FocusedElements | SVGInstances => None,
            ActiveModalDialog => self.ActiveModalDialog(),
            FullscreenElement => self.FullscreenElement(),
            InterestInvoker => self
                .PopupLifecycleState()
                .interest_targets
                .get(&self.Node(index).Id())
                .and_then(|id| self.FindNodeById(*id)),
            PopoverInvoker => self
                .PopupLifecycleState()
                .popovers
                .get(&self.Node(index).Id())
                .and_then(|data| data.invoker)
                .and_then(|id| self.FindNodeById(id)),
            MenuOwner => self.MenuOwnerForStyle(index),
            MenuItems => {
                let state = self.PopupLifecycleState();
                if !state.menu_elements_enabled {
                    return StyleNodes::Children(&[]);
                }
                let owner = self.Node(index).Id();
                return StyleNodes::Owned(
                    state
                        .menu_item_owners
                        .iter()
                        .filter(|(_, owning)| **owning == Some(owner))
                        .filter_map(|(&item, _)| self.FindNodeById(item))
                        .collect(),
                );
            }
            GeneratedPseudo(kind) => self.GeneratedPseudoElement(index, kind),
            InputPlaceholder => self.UAShadowPseudoElement(index, "-webkit-input-placeholder"),
            InterestTarget => {
                self.GetElementAttributeResolvingReferenceTarget(index, "interestfor")
            }
            UltimateOriginatingElement => Some(self.UltimateOriginatingElement(index)),
            ActiveOption => self.ActiveOption(index),
            OptionOwnerDataList => self.OptionOwnerDataList(index),
            OptionOwnerSelect => self.OptionOwnerSelect(index),
            SelectPartOwner => self.SelectUAPart(index).map(|(owner, _)| owner),
            SelectSlottedButton => self.SelectSlottedButton(index),
            SearchCancelButtonHost => self.SearchCancelButtonHost(index),
            TextControlEditingViewportHost => self.TextControlEditingViewportHost(index),
            TextControlInnerEditorHost => self.TextControlInnerEditorHost(index),
            TextFieldSpinButtonHost => self.TextFieldSpinButtonHost(index),
            SelectedScrollMarker => self.SelectedScrollMarker(index),
            ScrollMarkerGroupOwner => self.ScrollMarkerGroupOwner(index),
            MenuItemInvokedSubmenu => self.MenuItemInvokedSubmenu(index),
            AssignedNodes => return StyleNodes::Owned(self.AssignedNodes(index)),
        })
    }

    #[inline]
    fn Query(&self, index: usize) -> StyleNodeView<'_> {
        StyleNodeView::from_document(self, index)
    }

    #[inline]
    fn SetComputedStyle(
        &mut self,
        index: usize,
        change: ComputedStyleChange,
    ) -> Option<(usize, Persistent<ComputedStyle>)> {
        use ComputedStyleChange::*;
        let cleared = matches!(change, Clear);
        let ensure = matches!(change, Ensured(_) | Retain { ensure: true });
        match change {
            Resolved { style, impact, reattach } => {
                self.SetResolvedStyleWithImpact(index, style, impact);
                self.RecordStyleImpact(impact);
                if reattach {
                    self.RequireStyleReattachment(index);
                }
            }
            Ensured(style) => self.SetResolvedStyle(index, style),
            Retain { .. } => {}
            Clear => self.ClearResolvedStyle(index),
            Viewport(style) => {
                debug_assert_eq!(index, self.Root());
                self.SetViewportStyle(style);
                return None;
            }
            OverscrollParent(style) => {
                self.SetOverscrollAreaParentStyle(index, Some(style));
                return None;
            }
            Resources(resources) => {
                self.SetResolvedStyleResources(index, resources);
                self.RecordStyleImpact(StyleUpdateImpact::LAYOUT);
                return None;
            }
        }
        if self.Node(index).Type() != crate::DOMNodeType::kElement {
            return None;
        }
        // Blink Element::RecalcOwnStyle, element.cc:5725-5752. A generated
        // parent is styled after the exclusive element borrow ends.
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
}

mod resources;
pub use resources::*;
mod context;
pub use context::StyleDocumentContext;

impl IStyleDocument for crate::DOM {
    fn RecordPickerAppearance(&self, select: usize, is_base: bool) {
        Document::RecordPickerAppearance(self.GetDocument(), select, is_base)
    }
    fn UpdateDisplayLock(
        &self,
        index: usize,
        visibility: style_values::EContentVisibility,
        has_scroller: bool,
    ) -> bool {
        self.GetDocument()
            .UpdateDisplayLockForStyle(index, visibility, has_scroller)
    }

    fn DirtyFlags(&self, index: usize) -> &StyleDirtyFlags {
        self.GetDocument().DirtyFlags(index)
    }
    fn RecordScrollbarFontDependency(&mut self, index: usize) {
        self.GetDocumentMut().RecordScrollbarFontDependency(index)
    }

    fn GetDirtyTraverser(&self) -> StyleDirtyTraverser<'_> {
        self.GetDocument().GetDirtyTraverser()
    }
    fn InvalidateStyle(&mut self, cause: StyleInvalidationScope) {
        self.GetDocumentMut().InvalidateStyle(cause);
    }
    fn SetUserActionTargets(
        &mut self,
        hover: Option<crate::Element>,
        active: Option<crate::Element>,
    ) {
        self.GetDocumentMut().SetUserActionTargets(hover, active);
    }
    fn ClearDirty(&mut self, index: usize, kind: DirtyType) {
        self.GetDocumentMut().ClearDirty(index, kind);
    }

    fn SetCounterStyles(&mut self, counters: CounterStyles) {
        self.GetDocumentMut().SetCounterStyles(counters);
    }

    fn SetStyleSheet(&mut self, update: StyleSheetUpdate<'_>) {
        self.GetDocumentMut().SetStyleSheet(update)
    }

    fn StyleSheets(&self) -> StyleSheetCollection<'_> {
        IStyleDocument::StyleSheets(self.GetDocument())
    }
    fn Root(&self) -> usize {
        IStyleDocument::Root(self.GetDocument())
    }
    fn Traverse(&self, index: usize, relation: StyleRelation<'_>) -> StyleNodes<'_> {
        self.GetDocument().Traverse(index, relation)
    }
    fn Query(&self, index: usize) -> StyleNodeView<'_> {
        IStyleDocument::Query(self.GetDocument(), index)
    }
    fn SetComputedStyle(
        &mut self,
        index: usize,
        change: ComputedStyleChange,
    ) -> Option<(usize, Persistent<ComputedStyle>)> {
        self.GetDocumentMut()
            .SetComputedStyle(index, change)
    }
}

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
        let Some(scope) = scope else { return Some(self.Root()) };
        crate::Node { arena_id: scope.arena_id, node_id: scope.node_id }.StyleIndex(self)
    }

    pub fn DocumentElement(&self) -> Option<usize> {
        self.Traverse(self.Root(), StyleRelation::Children)
            .AsSlice()
            .iter()
            .copied()
            .find(|&i| {
                self.Query(i).node.Type() == crate::persistent_document::DOMNodeType::kElement
            })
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
            if self.Query(i).node.Type() == crate::persistent_document::DOMNodeType::kElement {
                return Some(i);
            }
        }
        self.Traverse(parent.unwrap_or(node), StyleRelation::ShadowHost)
            .First()
    }

    pub fn FlatTreeParentElement(&self, node: usize) -> Option<usize> {
        self.Traverse(node, StyleRelation::FlatParent)
            .First()
            .filter(|&i| {
                self.Query(i).node.Type() == crate::persistent_document::DOMNodeType::kElement
            })
    }
}
