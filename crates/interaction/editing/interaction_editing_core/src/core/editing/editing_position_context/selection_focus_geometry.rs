// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/frame_selection.cc:727-815.
//! FrameSelection::SelectionHasFocus for keyboard, clipboard, drag and pointer input.
use super::*;
use crate::core::editing::frame_selection_select_all::SelectAllFacts;
use crate::core::editing::selection_focus;

struct RangeSelectionFocus<'a> {
    caret: CaretSelectionFocus<'a>,
    selection: DOMSelection,
    focused: Option<u64>,
}
impl crate::core::editing::selection_focus::SelectionFocusDOM for RangeSelectionFocus<'_> {
    fn VisibleFlatSelection(
        &self,
    ) -> Option<crate::core::editing::selection_focus::SelectionFocusRange<Position<u64>>> {
        let (a, f, affinity) =
            super::selection_geometry::FlatSelection(&self.caret.context, self.selection);
        let s = crate::core::editing::visible_selection::CreateVisibleCharacterSelectionInFlatTree(
            &self.caret.context.Flat(),
            &a,
            &f,
            affinity,
        );
        let (start, end) = if EditingPositionContext::ComparePositions(
            &self.caret.context.Flat(),
            &s.anchor,
            &s.focus,
        ) == Some(Ordering::Greater)
        {
            (s.focus, s.anchor)
        } else {
            (s.anchor, s.focus)
        };
        (!start.IsNull())
            .then_some(crate::core::editing::selection_focus::SelectionFocusRange { start, end })
    }
    fn FocusedElement(&self) -> Option<u64> {
        self.focused
    }
    fn GetDocument(&self) -> &dom::Document {
        selection_focus::SelectionFocusDOM::GetDocument(&self.caret)
    }
    fn UpdateStyleAndLayoutForSelection(&self) {
        selection_focus::SelectionFocusDOM::UpdateStyleAndLayoutForSelection(&self.caret)
    }
    fn IsScrollControlOrMarkerGroupPseudo(&self, node: u64) -> bool {
        selection_focus::SelectionFocusDOM::IsScrollControlOrMarkerGroupPseudo(&self.caret, node)
    }
    fn SelectionAndFocusedVisiblePositionMatchEnabled(&self) -> bool {
        selection_focus::SelectionFocusDOM::SelectionAndFocusedVisiblePositionMatchEnabled(
            &self.caret,
        )
    }
    fn IsFocusable(&self, node: u64) -> bool {
        selection_focus::SelectionFocusDOM::IsFocusable(&self.caret, node)
    }
    fn VisiblePositionDeepEquivalent(&self, position: &Position<u64>) -> Option<Position<u64>> {
        selection_focus::SelectionFocusDOM::VisiblePositionDeepEquivalent(&self.caret, position)
    }
    fn GetFocusableArea(&self, node: u64) -> Option<u64> {
        selection_focus::SelectionFocusDOM::GetFocusableArea(&self.caret, node)
    }
}

impl EditingPositionContext<'_> {
    pub fn SelectionHasFocus(&self, selection: Option<DOMSelection>, focused: Option<u64>) -> bool {
        let Some(selection) = selection else {
            return false;
        };
        let context = self.Flat();
        let fallback = focused
            .or_else(|| {
                self.document
                    .DocumentElement()
                    .map(|i| self.document.Node(i).Id())
            })
            .unwrap_or(0);
        let anchor = SourcePosition(EditingPositionWithAffinity {
            position: selection.anchor,
            affinity: selection.affinity,
        });
        selection_focus::SelectionHasFocus(&RangeSelectionFocus {
            caret: CaretSelectionFocus {
                context,
                position: anchor.position,
                affinity: anchor.affinity,
                focused: fallback,
            },
            selection,
            focused,
        })
    }

    /// Shared by SelectAll and clipboard target selection. Both use the
    /// ordered start of the visible selection for text-control containment.
    pub(super) fn SelectionIsHidden(
        &self,
        visible: Option<DOMSelection>,
        start: Option<&Position<u64>>,
        has_focus: bool,
    ) -> bool {
        crate::core::editing::frame_selection::SelectionIsHidden(
            has_focus,
            start.and_then(|s| s.AnchorNode()).copied(),
            visible.is_some_and(|s| s.anchor != s.focus),
            |node| {
                text_offset_mapping::EnclosingTextControl(
                    self,
                    &Position::FirstPositionInNode(*node),
                )
                .is_some()
            },
        )
    }

    /// Editor::CanEditRichly (editor.cc:203-214) tests the visible anchor.
    pub(crate) fn CanEditRichly(&self, selection: Option<DOMSelection>) -> bool {
        self.VisibleDOMEndpoints(selection)
            .and_then(|s| s.anchor.node_id)
            .is_some_and(|node| {
                dom_values::editable::IsRichlyEditable(
                    &dom::persistent_document::DOMEditableFacts(self.document),
                    node,
                    Default::default(),
                )
            })
    }

    /// frame_selection.cc:1049-1130, editor_command.cc:1320-1364.
    pub(crate) fn SelectAllFacts(
        &self,
        selection: Option<DOMSelection>,
        focused: Option<u64>,
    ) -> SelectAllFacts {
        let document = self.document;
        let selection = self.VisibleDOMEndpoints(selection);
        let start = selection.map(|s| DOMSelectionStart(self, s));
        let has_focus = self.SelectionHasFocus(selection, focused);
        let hidden = self.SelectionIsHidden(selection, start.as_ref(), has_focus);
        // Node::NonBoundaryShadowTreeRootNode, node.cc:2126-2138.
        let shadow_root = start
            .as_ref()
            .and_then(|s| s.AnchorNode())
            .and_then(|node| document.FindNodeById(*node))
            .and_then(|mut node| {
                let shadow = document.ContainingShadowRoot(node)?;
                if node == shadow {
                    return None;
                }
                loop {
                    let parent = document.Node(node).Parent()?;
                    if parent == shadow {
                        return Some(node);
                    }
                    node = parent;
                }
            });
        let editable_root = start
            .as_ref()
            .filter(|s| {
                s.AnchorNode()
                    .is_some_and(|node| self.IsEditableNodeValue(node))
            })
            .and_then(|s| self.HighestEditableRoot(s));
        let editable_root_is_empty = editable_root
            .and_then(|root| document.FindNodeById(root))
            .is_some_and(|root| {
                let children = document.Node(root).Children();
                if children.is_empty() {
                    return true;
                }
                if children.len() != 1 {
                    return false;
                }
                let child = document.Node(children[0]);
                child.IsHTMLElement("br")
                    || (child.Type() == DOMNodeType::kText
                        && !self
                            .Layout(&child.Id())
                            .and_then(|node| node.EditingTextFacts(0, false))
                            .is_some_and(|facts| facts.has_non_collapsed_text))
            });
        SelectAllFacts {
            visible_selection_is_none: selection.is_none(),
            hidden,
            editable_root,
            editable_root_is_empty,
            shadow_root: shadow_root.map(|node| document.Node(node).Id()),
            shadow_host: shadow_root
                .and_then(|node| document.OwnerShadowHost(node))
                .map(|node| document.Node(node).Id()),
            document_element: document
                .DocumentElement()
                .map(|node| document.Node(node).Id()),
            body: document.BodyElement().map(|node| document.Node(node).Id()),
        }
    }
}
