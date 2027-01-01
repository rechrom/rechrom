// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/frame_selection.cc:231-243,
// selection_controller.cc:72-136 and bidi_adjustment.cc:536-589.
//! Hit testing shared by frame caret placement and pointer range selection.
use super::*;

/// FrameSelection::MoveCaretSelection, visible_units.cc:490-505 and
/// frame_selection.cc:231-243. The hit has already borrowed the resident paint
/// layers and queried LayoutObject::PositionForPoint; only source positions
/// cross this synchronous adapter boundary.
pub fn CaretSelectionForContentsHit(
    document: &Document,
    layout: LayoutOutput<'_>,
    selection: DOMSelection,
    target: u64,
    hit: Option<interaction_hit_testing::core::layout::hit_test_result::HitTestPositionData>,
    local_point: foundation::PhysicalOffset,
    options: layout::values::EditingPositionOptions,
    locale: &TextBreakLocale,
) -> Option<DOMSelection> {
    let position = match hit {
        Some(hit) => SourcePosition(hit.ResolveIn(document)?),
        None => Default::default(),
    };
    let ctx = EditingPositionContext {
        document,
        layout: Some(layout),
        flat: false,
        ui_locale: Some(locale),
        behavior: None,
    };
    let source = |position| {
        SourcePosition(EditingPositionWithAffinity {
            position,
            affinity: selection.affinity,
        })
    };
    let anchor = source(selection.anchor);
    let focus = source(selection.focus);
    let visible = visible_selection::CreateVisibleSelection(
        &ctx,
        &anchor.position,
        &focus.position,
        anchor.affinity,
    );
    let start = if EditingPositionContext::ComparePositions(&ctx, &visible.anchor, &visible.focus)
        == Some(Ordering::Greater)
    {
        &visible.focus
    } else {
        &visible.anchor
    };
    let hit = MouseSelectionHit {
        target,
        position,
        local_point,
        options,
    };
    let position = crate::core::editing::selection_hit_test::PositionRespectingEditingBoundary(
        &ctx, start, &hit,
    );
    let visible = VisiblePosition::Create(&ctx, position);
    let position = visible.ToPositionWithAffinity();
    NativeDOMSelection(&position.position, &position.position, position.affinity)
}

// BidiAdjustmentContext
impl EditingPositionContext<'_> {
    pub fn AdjustInlineBidiRange(
        &self,
        a: &PositionWithAffinity<u64>,
        b: &PositionWithAffinity<u64>,
    ) -> crate::core::editing::bidi_adjustment::BidiRangeAdjustment<u64> {
        use crate::core::editing::bidi_adjustment::BidiRangeAdjustment as R;
        use layout::values::EditingBidiRangeAdjustment as N;
        let dom = |p: &PositionWithAffinity<u64>| {
            NativePosition(
                &position_conversion::ToPositionInDOMTree(&self.Dom(), self, &p.position),
                p.affinity,
            )
        };
        let (Some(a), Some(b)) = (dom(a), dom(b)) else {
            return R::Unchanged;
        };
        let native = self.layout.unwrap().AdjustBidiRange(
            &a,
            &b,
            layout::values::EditingPositionOptions {
                bidi_caret_affinity: self.BidiCaretAffinityEnabled(),
                ..Default::default()
            },
        );
        let flat = |p| {
            position_conversion::ToPositionInFlatTree(
                &self.Dom(),
                self,
                &SourcePosition(EditingPositionWithAffinity {
                    position: p,
                    affinity: EditingTextAffinity::Downstream,
                })
                .position,
            )
        };
        match native {
            N::Unchanged => R::Unchanged,
            N::AdjustedBase(p) => R::AdjustedBase(flat(p)),
            N::AdjustedExtent(p) => R::AdjustedExtent(flat(p)),
        }
    }
}
pub struct MouseSelectionHit {
    target: u64,
    position: PositionWithAffinity<u64>,
    local_point: foundation::PhysicalOffset,
    options: layout::values::EditingPositionOptions,
}
// SelectionHitTestContext
impl EditingPositionContext<'_> {
    pub fn TargetNode(&self, h: &MouseSelectionHit) -> Option<u64> {
        Some(h.target)
    }
    pub fn TextControlForPosition(&self, p: &Position<u64>) -> Option<u64> {
        text_offset_mapping::EnclosingTextControl(
            &self.Dom(),
            &position_conversion::ToPositionInDOMTree(&self.Dom(), self, p),
        )
    }
    pub fn PlaceholderElement(&self, n: &u64) -> Option<u64> {
        self.document
            .TextControlPlaceholderElement(self.Index(n)?)
            .map(|i| self.document.Node(i).Id())
    }
    pub fn InnerEditorElement(&self, n: &u64) -> Option<u64> {
        self.document
            .TextControlInnerEditorElement(self.Index(n)?)
            .map(|i| self.document.Node(i).Id())
    }
    pub fn HaveSameOutOfFlowAncestor(&self, a: &u64, b: &u64) -> bool {
        self.layout
            .unwrap()
            .EditingHaveSameOutOfFlowAncestor(*a, *b)
    }
    pub fn VisibleToHitTesting(&self, n: &u64) -> bool {
        self.Layout(n)
            .is_some_and(|n| n.EditingVisibleToHitTesting())
    }
    pub fn HitPosition(&self, h: &MouseSelectionHit) -> PositionWithAffinity<u64> {
        h.position.clone()
    }
    pub fn PositionForPointInContainBoundary(
        &self,
        h: &MouseSelectionHit,
        target: &u64,
        editable: &u64,
    ) -> PositionWithAffinity<u64> {
        self.layout
            .unwrap()
            .EditingPositionForPointInContainBoundary(*target, *editable, &h.local_point, h.options)
            .map(|p| self.SourceCaretPosition(p))
            .unwrap_or_default()
    }
    pub fn NoExtendSelectionToUserSelectNoneOutOfFlowEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::NoExtendSelectionToUserSelectNoneOutOfFlowEnabled()
    }
    pub fn NoExtendSelectionToUserSelectNoneOutOfFlowUnlessEditableEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::NoExtendSelectionToUserSelectNoneOutOfFlowUnlessEditableEnabled()
    }
}

impl EditingPositionContext<'_> {
    pub fn NodeIsDraggable(&self, node: u64) -> bool {
        self.Layout(&node)
            .is_some_and(|n| n.EditingSelectionStartFacts().2 == style_values::EUserDrag::kElement)
    }
    pub fn PositionRespectingEditingBoundary(
        &self,
        anchor: EditingPosition,
        target: u64,
        hit: EditingPositionWithAffinity,
        local_point: foundation::PhysicalOffset,
        options: layout::values::EditingPositionOptions,
    ) -> Option<EditingPositionWithAffinity> {
        let hit = MouseSelectionHit {
            target,
            position: self.SourceCaretPosition(hit),
            local_point,
            options,
        };
        let anchor = self.SourceCaretPosition(EditingPositionWithAffinity {
            position: anchor,
            affinity: EditingTextAffinity::Downstream,
        });
        let position = crate::core::editing::selection_hit_test::PositionRespectingEditingBoundary(
            self,
            &anchor.position,
            &hit,
        );
        self.NativeCaretPosition(&position)
    }

    pub(crate) fn SpellCheckingEnabledOnElement(
        &self,
        node: &u64,
        page_default: bool,
    ) -> Option<bool> {
        let index = self.Index(node)?;
        let element = self.document.Node(index);
        (element.Type() == DOMNodeType::kElement && element.Namespace() == DOMNamespace::kHTML)
            .then(|| {
                self.document
                    .IsSpellCheckingEnabledForElement(index, Some(page_default))
                    && self.IsEditableNodeValue(node)
            })
    }
}

// Source: core/dom/node.cc:2038-2063, core/html/html_anchor_element.cc:295-299.
// Lend the flat-tree node facts to the same policy that drives cursor selection.
use interaction_hit_testing::core::dom::node_hit_test::SelectionStartNode;
struct SelectionStartFacts<'a, 'dom> {
    context: &'a EditingPositionContext<'dom>,
    node: u64,
}
impl<'dom> EditingPositionContext<'dom> {
    pub fn SelectionStartFacts(&self, node: u64) -> impl SelectionStartNode + '_ + use<'_, 'dom> {
        SelectionStartFacts {
            context: self,
            node,
        }
    }
}
impl SelectionStartNode for SelectionStartFacts<'_, '_> {
    fn CanStartSelectionOverride(&self) -> dom::persistent_document::CanStartSelectionOverride {
        self.context.Index(&self.node).map_or(
            dom::persistent_document::CanStartSelectionOverride::Node,
            |index| self.context.document.CanStartSelectionOverride(index),
        )
    }
    fn LockedAncestorPreventingPaint(&self) -> bool {
        self.context
            .Layout(&self.node)
            .is_some_and(|n| n.EditingSelectionStartFacts().0)
    }
    fn IsEditable(&self) -> bool {
        self.context.IsEditableNodeValue(&self.node)
    }
    fn LayoutSelectionStyle(&self) -> Option<(style_values::EUserSelect, style_values::EUserDrag)> {
        let (_, select, drag) = self
            .context
            .Layout(&self.node)?
            .EditingSelectionStartFacts();
        Some((select, drag))
    }

    fn FlatTreeParentForSelection(&self) -> Option<Self> {
        Some(Self {
            context: self.context,
            node: PositionTree::Parent(self.context, &self.node)?,
        })
    }
}
