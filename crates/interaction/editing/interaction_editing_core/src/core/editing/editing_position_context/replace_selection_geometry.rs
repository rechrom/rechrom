//! Live layout facts shared by fragment insertion, smart replacement,
//! paragraph splitting and typing. No command retains a layout node.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
use super::*;
use crate::core::editing::{
    commands::paragraph_break::BlockPlaceholderFacts,
    iterators::{text_iterator, text_iterator_behavior::TextIteratorBehavior},
};

impl interaction_query::structural::IReplacementQuery for EditingPositionContext<'_> {
    fn MoveByGrapheme(&self, p: &Position<u64>, forward: bool) -> Position<u64> {
        use crate::core::editing::position_iterator::{
            NextGraphemePosition, PreviousGraphemePosition,
        };
        if forward {
            NextGraphemePosition(self, p)
        } else {
            PreviousGraphemePosition(self, p)
        }
    }

    fn LayoutCanHaveChildren(&self, node: u64) -> bool {
        self.Layout(&node)
            .is_some_and(|n| n.EditingCanHaveChildren())
    }

    fn NodeHasVisibleLayoutText(&self, node: u64) -> bool {
        self.Layout(&node)
            .and_then(|n| n.EditingParagraphLayoutFacts().text)
            .is_some_and(|t| t.resolved_text_length > 0)
    }

    fn ListItemNumber(&self, node: u64) -> Option<i32> {
        self.Layout(&node)?.EditingListItemValue()
    }

    fn InlineAlwaysCreateLineBoxes(&self, node: u64) -> Option<bool> {
        self.Layout(&node)?.EditingInlineAlwaysCreateLineBoxes()
    }

    fn BlockPlaceholderFacts(&self, node: u64) -> BlockPlaceholderFacts {
        self.Layout(&node)
            .and_then(|n| n.EditingBlockFlowPlaceholderFacts())
            .map(|f| BlockPlaceholderFacts {
                block_flow: true,
                height_zero: f.stitched_height_is_zero,
                empty_list_item: f.is_layout_list_item && !f.has_layout_child,
            })
            .unwrap_or_default()
    }

    fn TestRenderingText(&self, holder: u64) -> Option<Vec<u16>> {
        let selection = self.VisibleDOMEndpoints(Some(DOMSelection {
            anchor: EditingPosition::new(holder, 0),
            focus: EditingPosition::new(holder, self.ChildCount(&holder)),
            affinity: EditingTextAffinity::Downstream,
        }))?;
        let start = DOMSelectionStart(self, selection);
        let end = SourcePosition(EditingPositionWithAffinity {
            position: selection.focus,
            affinity: selection.affinity,
        })
        .position;
        let mut behavior = TextIteratorBehavior::default();
        behavior
            .SetEmitsOriginalText(true)
            .SetIgnoresStyleVisibility(true);
        Some(text_iterator::PlainText(self, &start, &end, behavior))
    }

    fn CharacterCodePointAtVisibleBoundary(&self, position: &Position<u64>, before: bool) -> u32 {
        let mut visible = VisiblePosition::Create(
            self,
            PositionWithAffinity {
                position: position.clone(),
                affinity: TextAffinity::Downstream,
            },
        );
        if before {
            visible = visible_navigation::PreviousPositionOf(
                self,
                visible.DeepEquivalent(),
                Rule::CanCross,
            );
        }
        let canonical = visible_units::MostForwardCaretPosition(
            self,
            visible.DeepEquivalent(),
            Rule::CannotCross,
            SnapToClient::Editing,
        );
        if !canonical.IsOffsetInAnchor() {
            return 0;
        }
        let Some(node) = canonical
            .ComputeContainerNode(self)
            .filter(|n| self.IsText(n))
        else {
            return 0;
        };
        let Some(index) = self.Index(&node) else {
            return 0;
        };
        let text = self.document.CharacterDataUTF16Slice(index);
        let offset = canonical.ComputeOffsetInContainerNode(self);
        let Some(&first) = text.get(offset) else {
            return 0;
        };
        // WTF String::CodePointAtOrZero. The normalization wrapper narrows to UChar;
        // smart replacement retains this complete code point. Lone units survive.
        if (0xD800..=0xDBFF).contains(&first) {
            if let Some(&second) = text
                .get(offset + 1)
                .filter(|n| (0xDC00..=0xDFFF).contains(*n))
            {
                return 0x10000u32 + (((first as u32 - 0xD800) << 10) | (second as u32 - 0xDC00));
            }
        }
        u32::from(first)
    }
}
