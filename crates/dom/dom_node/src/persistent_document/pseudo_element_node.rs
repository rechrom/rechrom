//! Retained PseudoElement node identity, separate from the author child list.
//! Source: core/dom/pseudo_element.cc:196-214,744-787;
//! core/dom/events/event_path.cc:42-57,107-128.
use super::*;
use layout_style::style::computed_style_constants::PseudoId;

#[derive(Clone, Copy, Debug)]
pub struct DOMPseudoElementFacts {
    pub pseudo_id: PseudoId,
    pub originating_element: usize,
}
impl DOMPseudoElementFacts {
    /// Source subclass virtuals: scroll_button_pseudo_element.h:26,
    /// scroll_marker_pseudo_element.h:24, interest_button_pseudo_element.h:20.
    pub fn HasActivationBehavior(self) -> bool {
        matches!(
            self.pseudo_id,
            PseudoId::kPseudoIdScrollMarker
                | PseudoId::kPseudoIdInterestButton
                | PseudoId::kPseudoIdScrollButtonBlockStart
                | PseudoId::kPseudoIdScrollButtonInlineStart
                | PseudoId::kPseudoIdScrollButtonInlineEnd
                | PseudoId::kPseudoIdScrollButtonBlockEnd
        )
    }
    pub fn SupportsHitTesting(self) -> bool {
        // The three CSSPseudoElement feature inputs in source744-787 are all
        // stable in runtime_enabled_features.json5:1830-1840,4920-4921.
        matches!(
            self.pseudo_id,
            PseudoId::kPseudoIdBackdrop
                | PseudoId::kPseudoIdBefore
                | PseudoId::kPseudoIdAfter
                | PseudoId::kPseudoIdMarker
                | PseudoId::kPseudoIdInterestButton
                | PseudoId::kPseudoIdOverscrollBackdrop
                | PseudoId::kPseudoIdScrollMarker
                | PseudoId::kPseudoIdScrollMarkerGroupBefore
                | PseudoId::kPseudoIdScrollMarkerGroupAfter
                | PseudoId::kPseudoIdScrollButtonBlockStart
                | PseudoId::kPseudoIdScrollButtonInlineStart
                | PseudoId::kPseudoIdScrollButtonInlineEnd
                | PseudoId::kPseudoIdScrollButtonBlockEnd
                | PseudoId::kPseudoIdViewTransition
                | PseudoId::kPseudoIdViewTransitionGroup
                | PseudoId::kPseudoIdViewTransitionImagePair
                | PseudoId::kPseudoIdViewTransitionOld
                | PseudoId::kPseudoIdViewTransitionNew
        )
    }
}
impl PersistentDocument {
    // Source: Node::kElementChildPseudoOrder and
    // LayoutTreeBuilderTraversal::FirstChild/NextSibling,
    // node.h:321-343; layout_tree_builder_traversal.cc:103-178,355-383.
    // kPseudoIdColumn is an indexed owner which is not yet admitted by this
    // DOM allocator; ordinary children occupy the explicit None position.
    const LAYOUT_TREE_BUILDER_PSEUDO_ORDER: [Option<PseudoId>; 18] = [
        Some(PseudoId::kPseudoIdScrollMarkerGroupBefore),
        Some(PseudoId::kPseudoIdMarker),
        Some(PseudoId::kPseudoIdScrollMarker),
        Some(PseudoId::kPseudoIdScrollButtonBlockStart),
        Some(PseudoId::kPseudoIdScrollButtonInlineStart),
        Some(PseudoId::kPseudoIdScrollButtonInlineEnd),
        Some(PseudoId::kPseudoIdScrollButtonBlockEnd),
        Some(PseudoId::kPseudoIdOverscrollAreaParent),
        Some(PseudoId::kPseudoIdCheckMark),
        Some(PseudoId::kPseudoIdBefore),
        None,
        Some(PseudoId::kPseudoIdAfter),
        Some(PseudoId::kPseudoIdExpandIcon),
        Some(PseudoId::kPseudoIdPickerIcon),
        Some(PseudoId::kPseudoIdInterestButton),
        Some(PseudoId::kPseudoIdScrollMarkerGroupAfter),
        Some(PseudoId::kPseudoIdSkeleton),
        Some(PseudoId::kPseudoIdViewTransition),
    ];

    fn LayoutTreeBuilderChildAtSlot(&self, parent: usize, slot: Option<PseudoId>) -> Option<usize> {
        match slot {
            None => self.FlatTreeChildren(parent).first().copied(),
            Some(PseudoId::kPseudoIdViewTransition) if self.DocumentElement() == Some(parent) => {
                None
            }
            Some(pseudo) => self.GeneratedPseudoElement(parent, pseudo),
        }
    }

    /// Native node order used by focus reading-flow traversal. This returns
    /// one live identity and never materializes a parallel child list.
    pub fn LayoutTreeBuilderFirstChild(&self, parent: usize) -> Option<usize> {
        Self::LAYOUT_TREE_BUILDER_PSEUDO_ORDER
            .into_iter()
            .find_map(|slot| self.LayoutTreeBuilderChildAtSlot(parent, slot))
    }

    pub fn LayoutTreeBuilderNextSibling(&self, node: usize) -> Option<usize> {
        if self.PseudoElementFacts(node).is_none() {
            if let Some(next) = self.FlatTreeNextSibling(node) {
                return Some(next);
            }
        }
        let parent = if self.PseudoElementFacts(node).is_some() {
            self.Node(node).Parent()
        } else {
            self.FlatTreeParent(node)
        }?;
        let current = self.PseudoElementFacts(node).map(|facts| facts.pseudo_id);
        let start = Self::LAYOUT_TREE_BUILDER_PSEUDO_ORDER
            .iter()
            .position(|slot| *slot == current)?;
        Self::LAYOUT_TREE_BUILDER_PSEUDO_ORDER[start + 1..]
            .iter()
            .copied()
            .find_map(|slot| self.LayoutTreeBuilderChildAtSlot(parent, slot))
    }

    // Source: LayoutTreeBuilderTraversal::Parent, LastChild and
    // PreviousSibling, layout_tree_builder_traversal.cc: the reverse of
    // FirstChild/NextSibling above over the same pseudo order. A
    // PseudoElement's parent is its parentNode, otherwise the flat-tree
    // parent (no display:contents skipping, unlike LayoutTreeBuilderParent,
    // which is LayoutTreeBuilderTraversal::LayoutParent).
    pub fn LayoutTreeBuilderTraversalParent(&self, node: usize) -> Option<usize> {
        if self.PseudoElementFacts(node).is_some() {
            self.Node(node).Parent()
        } else {
            self.FlatTreeParent(node)
        }
    }

    fn LayoutTreeBuilderLastChildAtSlot(
        &self,
        parent: usize,
        slot: Option<PseudoId>,
    ) -> Option<usize> {
        match slot {
            None => self.FlatTreeChildren(parent).last().copied(),
            _ => self.LayoutTreeBuilderChildAtSlot(parent, slot),
        }
    }

    pub fn LayoutTreeBuilderLastChild(&self, parent: usize) -> Option<usize> {
        Self::LAYOUT_TREE_BUILDER_PSEUDO_ORDER
            .into_iter()
            .rev()
            .find_map(|slot| self.LayoutTreeBuilderLastChildAtSlot(parent, slot))
    }

    pub fn LayoutTreeBuilderPreviousSibling(&self, node: usize) -> Option<usize> {
        if self.PseudoElementFacts(node).is_none() {
            if let Some(previous) = self.FlatTreePreviousSibling(node) {
                return Some(previous);
            }
        }
        let parent = self.LayoutTreeBuilderTraversalParent(node)?;
        let current = self.PseudoElementFacts(node).map(|facts| facts.pseudo_id);
        let end = Self::LAYOUT_TREE_BUILDER_PSEUDO_ORDER
            .iter()
            .position(|slot| *slot == current)?;
        Self::LAYOUT_TREE_BUILDER_PSEUDO_ORDER[..end]
            .iter()
            .rev()
            .copied()
            .find_map(|slot| self.LayoutTreeBuilderLastChildAtSlot(parent, slot))
    }

    pub fn PseudoElementFacts(&self, node: usize) -> Option<DOMPseudoElementFacts> {
        self.generated_pseudo_facts.get(&node).copied()
    }
    pub fn GeneratedPseudoElement(&self, parent: usize, kind: PseudoId) -> Option<usize> {
        self.generated_pseudo_elements
            .get(&parent)?
            .get(&kind)
            .copied()
    }
    /// Element::GetStyledPseudoElement (element.cc) for a pseudo-element
    /// named as CSSSelectorParser::ParsePseudoElement resolved it (the
    /// lowercase name without colons, css_selector_parser.cc:1014-1121):
    /// the generated pseudo-element node of `parent`, if it exists.
    pub fn GeneratedPseudoElementNamed(&self, parent: usize, name: &str) -> Option<usize> {
        let kind = match name {
            "before" => PseudoId::kPseudoIdBefore,
            "after" => PseudoId::kPseudoIdAfter,
            "marker" => PseudoId::kPseudoIdMarker,
            "first-letter" => PseudoId::kPseudoIdFirstLetter,
            "backdrop" => PseudoId::kPseudoIdBackdrop,
            "placeholder" => PseudoId::kPseudoIdPlaceholder,
            "scroll-marker" => PseudoId::kPseudoIdScrollMarker,
            _ => return None,
        };
        self.GeneratedPseudoElement(parent, kind)
    }
    /// The pseudo node is a DOM owner, never an author-tree child or a Layout
    /// alias. Its style is the same immutable owner subsequently sent to Layout.
    pub fn EnsureGeneratedPseudoElement(
        &mut self,
        parent: usize,
        kind: PseudoId,
        style: Persistent<StyleComputedStyle>,
    ) -> usize {
        let node = if let Some(node) = self.GeneratedPseudoElement(parent, kind) {
            node
        } else {
            let node = self.Allocate(
                DOMNodeType::kElement,
                self.Node(parent).Namespace(),
                String::from("::pseudo"),
                String::new(),
                Vec::new(),
            );
            self.arena[node].parent = Some(parent);
            self.generated_pseudo_elements
                .entry(parent)
                .or_default()
                .insert(kind, node);
            self.arena[node].is_in_canvas_subtree = self.IsInCanvasSubtree(parent);
            let origin = self
                .PseudoElementFacts(parent)
                .map_or(parent, |p| p.originating_element);
            self.generated_pseudo_facts.insert(
                node,
                DOMPseudoElementFacts {
                    pseudo_id: kind,
                    originating_element: origin,
                },
            );
            self.ultimate_originating_elements.insert(node, origin);
            if matches!(
                kind,
                PseudoId::kPseudoIdScrollMarkerGroupBefore
                    | PseudoId::kPseudoIdScrollMarkerGroupAfter
            ) {
                // ScrollMarkerGroupPseudoElement constructor, source.cc:47-52.
                self.arena[node].scroll_marker_group_data = Some(Box::default());
            }
            node
        };
        let mut resolved = ResolvedNodeStyle::default();
        resolved.computed_style_owner = style;
        self.arena[node].resolved_style.style = Some(std::sync::Arc::new_in(resolved, self.style_allocator.clone()));
        node
    }
    pub(crate) fn DetachGeneratedPseudoElement(&mut self, parent: usize, kind: PseudoId) {
        if let Some(node) = self
            .generated_pseudo_elements
            .get_mut(&parent)
            .and_then(|pseudos| pseudos.remove(&kind))
        {
            self.DetachGeneratedPseudoElement(node, PseudoId::kPseudoIdMarker);
            // ScrollMarkerPseudoElement::Dispose / ScrollMarkerGroupPseudoElement::
            // Dispose (scroll_marker_pseudo_element.cc:279-282,
            // scroll_marker_group_pseudo_element.cc:187-202).
            match kind {
                PseudoId::kPseudoIdScrollMarker => self.DisposeScrollMarker(node),
                PseudoId::kPseudoIdScrollMarkerGroupBefore
                | PseudoId::kPseudoIdScrollMarkerGroupAfter => self.DisposeScrollMarkerGroup(node),
                _ => {}
            }
            // PseudoElement::Dispose: DetachLayoutTree (hover/active pointer
            // adjustment and DidDetach) before SetParentNode(nullptr).
            self.UserActionPseudoElementDisposed(node);
            self.arena[node].parent = None;
            self.SetIsInCanvasSubtree(node, false);
        }
    }
    fn BindDefaultMarker(&mut self, parent: usize, style: &StyleComputedStyle) {
        if matches!(
            style.Display(),
            style_values::EDisplay::kListItem
                | style_values::EDisplay::kInlineListItem
                | style_values::EDisplay::kFlowRootListItem
                | style_values::EDisplay::kInlineFlowRootListItem
        ) {
            // Move the existing default marker style creation to its DOM
            // PseudoElement owner so Layout receives this same style pointer.
            let mut builder =
                layout_style::style::computed_style::ComputedStyleBuilder::from_style(style);
            builder.SetDisplay(style_values::EDisplay::kInline);
            builder.SetStyleType(PseudoId::kPseudoIdMarker);
            builder.AdjustStyleForMarker(style);
            let owner = Persistent::from_ptr(builder.TakeStyle().cast_mut());
            self.EnsureGeneratedPseudoElement(parent, PseudoId::kPseudoIdMarker, owner);
        } else {
            self.DetachGeneratedPseudoElement(parent, PseudoId::kPseudoIdMarker)
        }
    }
    fn BindGeneratedPseudoStyle(
        &mut self,
        parent: usize,
        kind: PseudoId,
        pseudo: Option<&PseudoElement>,
    ) {
        let Some(pseudo) = pseudo else {
            self.DetachGeneratedPseudoElement(parent, kind);
            return;
        };
        if pseudo.computed_style_owner.Get().is_null() {
            self.DetachGeneratedPseudoElement(parent, kind);
            return;
        }
        let node =
            self.EnsureGeneratedPseudoElement(parent, kind, pseudo.computed_style_owner.clone());
        if let Some(marker) = pseudo.marker.as_deref() {
            self.BindGeneratedPseudoStyle(node, PseudoId::kPseudoIdMarker, Some(marker));
        } else if let Some(style) = unsafe { pseudo.computed_style_owner.Get().as_ref() } {
            self.BindDefaultMarker(node, style);
        }
    }
    // Element::UpdatePseudoElement(kOverscrollAreaParent) ignores parent
    // ComputedStyle pseudo bits; source tracker membership decides existence.
    pub fn SetOverscrollAreaParentStyle(
        &mut self,
        area: usize,
        style: Option<Persistent<StyleComputedStyle>>,
    ) {
        let kind = PseudoId::kPseudoIdOverscrollAreaParent;
        let old = self.GeneratedPseudoElement(area, kind);
        let same = match (old, style.as_ref()) {
            (Some(node), Some(style)) => self
                .ResolvedStyleFor(node)
                .and_then(|old| old.ComputedStyle())
                .zip(unsafe { style.Get().as_ref() })
                .is_some_and(|(old, new)| old == new),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some(style) = style {
            self.EnsureGeneratedPseudoElement(area, kind, style);
        } else {
            self.DetachGeneratedPseudoElement(area, kind);
        }
        let container = self
            .GetOverscrollContainer(area)
            .or_else(|| self.Node(area).Parent());
        if let Some(container) = container {
            let id = self.Node(container).Id();
            self.StyleStateMut().layout_reattach_nodes.insert(id);
            self.RecordLayoutInputChange(container);
        }
    }
    pub(super) fn BindGeneratedPseudoElements(&mut self, parent: usize, style: &ResolvedNodeStyle) {
        self.BindGeneratedPseudoStyle(parent, PseudoId::kPseudoIdBefore, style.before.as_ref());
        self.BindGeneratedPseudoStyle(parent, PseudoId::kPseudoIdAfter, style.after.as_ref());
        self.BindGeneratedPseudoStyle(
            parent,
            PseudoId::kPseudoIdFirstLetter,
            style.first_letter.as_ref(),
        );
        if let Some(marker) = style.marker.as_ref() {
            self.BindGeneratedPseudoStyle(parent, PseudoId::kPseudoIdMarker, Some(marker));
        } else if let Some(style) = style.ComputedStyle() {
            self.BindDefaultMarker(parent, style);
        }
        // Element::UpdateBackdropPseudoElement (element.cc:10641-10678) and
        // SetAssociatedPseudoElement (element.cc:11001-11048): the ::backdrop
        // PseudoElement exists while its originating element's style
        // generates one (CanGeneratePseudoElement, element.cc:11516-11524).
        self.BindGeneratedPseudoStyle(
            parent,
            PseudoId::kPseudoIdBackdrop,
            style.backdrop.as_ref(),
        );
        // Element::UpdatePseudoElement(kPseudoIdScrollMarkerGroupBefore /
        // kPseudoIdScrollMarker / kPseudoIdScrollMarkerGroupAfter)
        // (element.cc:5394-5436): the ScrollMarkerGroupPseudoElement /
        // ScrollMarkerPseudoElement owners exist while the style recalc
        // generated them.
        self.BindGeneratedPseudoStyle(
            parent,
            PseudoId::kPseudoIdScrollMarkerGroupBefore,
            style.scroll_marker_group_before.as_ref(),
        );
        self.BindGeneratedPseudoStyle(
            parent,
            PseudoId::kPseudoIdScrollMarker,
            style.scroll_marker.as_ref(),
        );
        self.BindGeneratedPseudoStyle(
            parent,
            PseudoId::kPseudoIdScrollMarkerGroupAfter,
            style.scroll_marker_group_after.as_ref(),
        );
        // The scroll-target-group scope tree follows the element's new
        // ComputedStyle (OrderedScope<HTMLAnchorElement>::CreatesScope).
        let creates_scope = style
            .ComputedStyle()
            .is_some_and(|computed| !computed.ScrollTargetGroupNone());
        self.UpdateScrollTargetGroupScope(parent, creates_scope);
    }

    /// Whether any ScrollMarkerGroupPseudoElement exists in this document
    /// (the layout-tree rebuild widens around their scrollers).
    pub fn HasScrollMarkerGroups(&self) -> bool {
        self.generated_pseudo_facts.values().any(|facts| {
            matches!(
                facts.pseudo_id,
                PseudoId::kPseudoIdScrollMarkerGroupBefore
                    | PseudoId::kPseudoIdScrollMarkerGroupAfter
            )
        })
    }

    /// The ScrollMarkerGroupPseudoElement `element` originates, before or
    /// after (an element has at most one: scroll-marker-group is one value).
    pub fn ScrollMarkerGroupPseudoElement(&self, element: usize) -> Option<usize> {
        self.GeneratedPseudoElement(element, PseudoId::kPseudoIdScrollMarkerGroupBefore)
            .or_else(|| {
                self.GeneratedPseudoElement(element, PseudoId::kPseudoIdScrollMarkerGroupAfter)
            })
    }

    /// ComputedStyle::IsRenderedInTopLayer (computed_style.cc:2967-2978,
    /// OverlayProperty enabled): an element in the top layer whose `overlay`
    /// is auto, or the ::backdrop of an element in the top layer. Such a box
    /// is a child of the LayoutView (LayoutTreeBuilderForElement::
    /// ParentLayoutObject, layout_tree_builder.cc:85-88).
    pub fn IsRenderedInTopLayer(&self, node: usize) -> bool {
        if let Some(facts) = self.PseudoElementFacts(node) {
            return facts.pseudo_id == PseudoId::kPseudoIdBackdrop
                && self.IsInTopLayer(facts.originating_element);
        }
        self.IsInTopLayer(node)
            && self
                .ResolvedStyleFor(node)
                .and_then(|style| style.ComputedStyle())
                .is_some_and(|style| style.Overlay() == style_values::EOverlay::kAuto)
    }
}
