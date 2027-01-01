//! Read-only geometry for one synchronous typing deletion query.
//! Source typing_command.cc:179-193,931-1067,1124-1223.
use super::*;
use crate::core::editing::selection_modifier::{ISelectionModifierEngine, SelectionMove, SelectionMovement, SelectionModifyAlteration, ModifyDirection};
use crate::core::editing::{
    editing_owners::ImeTypingSelection as Selection, visible_selection::VisibleSelection,
};

pub struct Geometry<'a> {
    modifier: &'a dyn ISelectionModifierEngine,
    flat: EditingPositionContext<'a>,
    dom: EditingPositionContext<'a>,
}
fn Raw(selection: DOMSelection) -> VisibleSelection<u64> {
    let anchor = SourcePosition(EditingPositionWithAffinity {
        position: selection.anchor,
        affinity: selection.affinity,
    });
    let focus = SourcePosition(EditingPositionWithAffinity {
        position: selection.focus,
        affinity: selection.affinity,
    });
    VisibleSelection {
        anchor: anchor.position,
        focus: focus.position,
        affinity: anchor.affinity,
    }
}
impl<'a> Geometry<'a> {
    pub(crate) fn new(flat: EditingPositionContext<'a>, modifier: &'a dyn ISelectionModifierEngine) -> Self {
        Self {
            modifier,
            flat,
            dom: flat.Dom(),
        }
    }

    pub fn Extend(
        &self,
        state: &mut SelectionMovement,
        direction: ModifyDirection,
        granularity: crate::core::editing::text_granularity::TextGranularity,
    ) {
        self.modifier.Modify(
            &self.flat,
            state,
            SelectionModifyAlteration::Extend,
            SelectionMove::Step { direction, granularity },
        );
    }

    pub fn Geometry(&self) -> &EditingPositionContext<'a> {
        &self.flat
    }
    pub fn DOMGeometry(&self) -> &EditingPositionContext<'a> {
        &self.dom
    }
    pub fn RawDOMSelection(&self, selection: &Selection) -> VisibleSelection<u64> {
        Raw(selection.0)
    }
    pub fn ConvertRawDOMSelectionToFlat(&self, selection: &Selection) -> VisibleSelection<u64> {
        let (anchor, focus, affinity) = selection_geometry::FlatSelection(&self.flat, selection.0);
        VisibleSelection {
            anchor,
            focus,
            affinity,
        }
    }
    pub fn ComputeVisibleDOMSelection(&self, selection: &Selection) -> VisibleSelection<u64> {
        CreateVisibleDOMSelectionForFocus(
            self.dom.document,
            self.dom.layout.expect("resident deletion geometry"),
            Some(selection.0),
        )
        .map(Raw)
        .unwrap_or_default()
    }
    pub fn BuildDOMSelection(&self, selection: &VisibleSelection<u64>) -> Selection {
        Selection(
            NativeDOMSelection(&selection.anchor, &selection.focus, selection.affinity)
                .expect("nonnull source deletion selection"),
        )
    }
    pub fn EnclosingTableCell(&self, position: &Position<u64>) -> Option<u64> {
        EditingPositionContext::EnclosingTableCell(&self.dom, position)
    }
    pub fn TableElementJustBefore(&self, position: &VisiblePosition<u64>) -> Option<u64> {
        EditingPositionContext::TableElementJustBefore(&self.dom, position)
    }
    pub fn TableElementJustAfter(&self, position: &VisiblePosition<u64>) -> Option<u64> {
        let downstream = visible_units::MostForwardCaretPosition(
            &self.dom,
            position.DeepEquivalent(),
            Rule::CannotCross,
            SnapToClient::Editing,
        );
        let node = *downstream.AnchorNode()?;
        (PositionDOM::IsDisplayInsideTable(&self.dom, &node)
            && downstream.AtFirstEditingPositionForNode(&self.dom))
        .then_some(node)
    }
    pub fn CaretMinOffset(&self, node: &u64) -> usize {
        self.dom
            .Layout(node)
            .and_then(|node| node.EditingTextFacts(0, false))
            .map_or(0, |facts| facts.caret_min_offset)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct AnonymousPlaceholderFacts<N> {
    pub is_br: bool,
    pub has_layout_sibling: bool,
    pub parent_is_anonymous: bool,
    pub previous_parent_non_pseudo_node: Option<N>,
}
impl EditingPositionContext<'_> {
    pub fn AnonymousPlaceholderFacts(&self, node: &u64) -> Option<AnonymousPlaceholderFacts<u64>> {
        let facts = self.Layout(node)?.EditingAnonymousPlaceholderFacts();
        Some(AnonymousPlaceholderFacts {
            is_br: facts.is_br,
            has_layout_sibling: facts.has_layout_sibling,
            parent_is_anonymous: facts.parent_is_anonymous,
            previous_parent_non_pseudo_node: facts.previous_parent_non_pseudo_node,
        })
    }
}
