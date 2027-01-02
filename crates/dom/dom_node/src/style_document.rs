// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Borrowed inputs and element publication for a style pass. Indices belong
//! to the current document. Keep handles, not indices, across documents.

use crate::persistent_document::ResolvedNodeStyle;
pub use crate::style_state::{StyleDirtyNode, StyleDirtyTraverser};
use crate::style_state::{StyleState, StyleUpdateImpact};
use crate::Document;
mod sheets;
pub use sheets::StyleSheetCollection;

/// StyleSheets lends its collection. Only Active() enumerates the scoped
/// candidates, and only on a cache miss.
pub trait IStyleDocument {
    fn GetDirtyTraverser(&self) -> StyleDirtyTraverser<'_>;
    /// Acknowledge a completed style pass. Layout and paint have separate dirty sets.
    fn ClearDirty(&mut self);
    fn StyleSheets(&self) -> StyleSheetCollection<'_>;
    fn Root(&self) -> usize;
    fn Traverse(&self, index: usize, relation: StyleRelation) -> StyleNodes<'_>;
    fn Query(&self, index: usize) -> StyleNodeView<'_>;
    fn SetComputedStyle(
        &mut self,
        index: usize,
        style: Option<ResolvedNodeStyle>,
        impact: Option<StyleUpdateImpact>,
    );
}

/// DOM relatives and distribution edges are separate. A selector walks DOM
/// siblings even when style inheritance follows a slot or shadow host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleRelation {
    Parent,
    Children,
    PreviousSibling,
    NextSibling,
    ShadowRoot,
    ShadowHost,
    TreeScopeRoot,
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
    SelectSlottedButton,
    SearchCancelButtonHost,
    TextControlEditingViewportHost,
    TextControlInnerEditorHost,
    TextFieldSpinButtonHost,
    SelectedScrollMarker,
    ScrollMarkerGroupOwner,
    MenuItemInvokedSubmenu,
    OverscrollContainer,
}

/// Singular edges and ordinary children require no allocation.
pub enum StyleNodes<'a> {
    Single(Option<usize>),
    Children(&'a [usize]),
    Owned(Vec<usize>),
}

impl<'a> StyleNodes<'a> {
    #[inline]
    pub fn AsSlice(&self) -> &[usize] {
        match self {
            Self::Single(node) => node.as_slice(),
            Self::Children(nodes) => nodes,
            Self::Owned(nodes) => nodes,
        }
    }

    #[inline]
    pub fn First(&self) -> Option<usize> {
        self.AsSlice().first().copied()
    }
}

mod node;
pub use node::{StyleNode, StyleNodeFlags, StyleNodeState, StyleNodeView};

impl IStyleDocument for Document {
    #[inline]
    fn GetDirtyTraverser(&self) -> StyleDirtyTraverser<'_> {
        self.StyleState().DirtyTraverser(self)
    }

    fn ClearDirty(&mut self) {
        self.StyleStateMut().ClearStyleDirty();
    }

    fn StyleSheets(&self) -> StyleSheetCollection<'_> {
        StyleSheetCollection::from_document(self)
    }

    #[inline]
    fn Root(&self) -> usize {
        Document::Root(self)
    }

    #[inline]
    fn Traverse(&self, index: usize, relation: StyleRelation) -> StyleNodes<'_> {
        use StyleRelation::*;
        StyleNodes::Single(match relation {
            Parent => self.Node(index).Parent(),
            Children => return StyleNodes::Children(self.Node(index).Children()),
            PreviousSibling => self.Node(index).PreviousSibling(),
            NextSibling => self.Node(index).NextSibling(),
            ShadowRoot => self.ShadowRoot(index),
            ShadowHost => self.ShadowHost(index),
            TreeScopeRoot => Some(self.TreeScopeRoot(index)),
            FlatParent => self.FlatTreeParent(index),
            LayoutParent => self.LayoutTreeBuilderTraversalParent(index),
            LayoutFirstChild => self.LayoutTreeBuilderFirstChild(index),
            LayoutLastChild => self.LayoutTreeBuilderLastChild(index),
            LayoutNextSibling => self.LayoutTreeBuilderNextSibling(index),
            FlattenedAssignedNodes => {
                return StyleNodes::Owned(self.FlattenedAssignedNodes(index))
            }
            AssignedSlot => self.AssignedSlot(index),
            CorrespondingSVGElement => self.CorrespondingSVGElement(index),
            VTTOriginatingElement => self.VTTOriginatingElementForStyle(),
            ActiveModalDialog => self.ActiveModalDialog(),
            FullscreenElement => self.FullscreenElement(),
            InterestInvoker => self.PopupLifecycleState().interest_targets
                .get(&self.Node(index).Id()).and_then(|id| self.FindNodeById(*id)),
            PopoverInvoker => self.PopupLifecycleState().popovers
                .get(&self.Node(index).Id()).and_then(|data| data.invoker)
                .and_then(|id| self.FindNodeById(id)),
            MenuOwner => self.MenuOwnerForStyle(index),
            MenuItems => {
                let state = self.PopupLifecycleState();
                if !state.menu_elements_enabled {
                    return StyleNodes::Children(&[]);
                }
                let owner = self.Node(index).Id();
                return StyleNodes::Owned(state.menu_item_owners.iter()
                    .filter(|(_, owning)| **owning == Some(owner))
                    .filter_map(|(&item, _)| self.FindNodeById(item))
                    .collect());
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
            SelectSlottedButton => self.SelectSlottedButton(index),
            SearchCancelButtonHost => self.SearchCancelButtonHost(index),
            TextControlEditingViewportHost => self.TextControlEditingViewportHost(index),
            TextControlInnerEditorHost => self.TextControlInnerEditorHost(index),
            TextFieldSpinButtonHost => self.TextFieldSpinButtonHost(index),
            SelectedScrollMarker => self.SelectedScrollMarker(index),
            ScrollMarkerGroupOwner => self.ScrollMarkerGroupOwner(index),
            MenuItemInvokedSubmenu => self.MenuItemInvokedSubmenu(index),
            OverscrollContainer => self.GetOverscrollContainer(index),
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
        style: Option<ResolvedNodeStyle>,
        impact: Option<StyleUpdateImpact>,
    ) {
        match (style, impact) {
            (Some(style), Some(impact)) => self.SetResolvedStyleWithImpact(index, style, impact),
            (Some(style), None) => self.SetResolvedStyle(index, style),
            (None, _) => self.ClearResolvedStyle(index),
        }
    }
}

mod resources;
pub use resources::*;
mod services;
pub use services::*;

impl IStyleDocument for crate::DOM {
    fn GetDirtyTraverser(&self) -> StyleDirtyTraverser<'_> {
        self.GetDocument().GetDirtyTraverser()
    }
    fn ClearDirty(&mut self) {
        self.GetDocumentMut().ClearDirty();
    }
    fn StyleSheets(&self) -> StyleSheetCollection<'_> {
        IStyleDocument::StyleSheets(self.GetDocument())
    }
    fn Root(&self) -> usize {
        self.GetDocument().Root()
    }
    fn Traverse(&self, index: usize, relation: StyleRelation) -> StyleNodes<'_> {
        self.GetDocument().Traverse(index, relation)
    }
    fn Query(&self, index: usize) -> StyleNodeView<'_> {
        self.GetDocument().Query(index)
    }
    fn SetComputedStyle(
        &mut self,
        index: usize,
        style: Option<ResolvedNodeStyle>,
        impact: Option<StyleUpdateImpact>,
    ) {
        self.GetDocumentMut().SetComputedStyle(index, style, impact)
    }
}

// Shared projections of the borrowed tree. None of these require a
// separate host implementation or another entry in the document vtable.
impl dyn IStyleDocumentHost {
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
