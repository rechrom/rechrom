//! Native adapters for the borrowed style document contract.
use crate::{style_state::StyleUpdateImpact, Document};
use foundation::Persistent;
use layout_style::style::{computed_style::ComputedStyle, computed_style_constants::PseudoId};
pub use style_contracts::style_document::*;
mod node;
mod sheets;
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
        StyleNodeView::from_node(self.Node(index), self.ResolvedStyleFor(index), self, index)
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
            Resolved {
                style,
                impact,
                reattach,
            } => {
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
        self.GetDocumentMut().SetComputedStyle(index, change)
    }
}
