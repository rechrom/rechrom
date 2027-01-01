//! InputMethodController saves and restores the current selection around
//! composition events. Each read uses the same frame as the edit.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/ime/input_method_controller.cc:563-598,1358-1368,1377-1415.
use super::{controller::TypingContinuation, frame::FrameComposition, range::PageCompositionRange};
use interaction_editing_core::core::editing::{
    editing_owners::{ReadNode, Selection},
    editing_position_context::{EditingPositionContext, RangeForOffsets, RangePositions},
    iterators::{text_iterator, text_iterator_behavior::TextIteratorBehavior},
    plain_text_range::PlainTextRange,
    position::Position,
};

fn EditableLength(ctx: &EditingPositionContext<'_>, root: u64) -> Option<i32> {
    text_iterator::RangeLength(
        ctx,
        &Position::FirstPositionInNode(root),
        &Position::LastPositionInNode(ctx, &root),
        TextIteratorBehavior::AllVisiblePositionsRangeLengthBehavior(),
    )
    .try_into()
    .ok()
}

impl FrameComposition<'_> {
    fn WithPositions<T>(
        &self,
        read: impl FnOnce(&EditingPositionContext<'_>) -> Option<T>,
    ) -> Option<T> {
        let selection = self.Selection();
        selection
            .Frame()?
            .SelectionView()
            .WithEditingPositions(selection.Document(), read)?
    }

    pub(crate) fn IsNone(&self) -> bool {
        self.Selection().Current().is_none()
    }
    pub(crate) fn IsHandleVisible(&self) -> bool {
        self.Selection().Selections().SelectionHandlesVisible()
    }
    pub(crate) fn SelectedText(&self) -> Vec<u16> {
        let selection = self.Selection();
        if selection.Selections().ActiveControl().is_none() {
            return self
                .WithPositions(|ctx| {
                    let (range, _) =
                        ctx.SelectionRangeWithDirection(selection.Selections().DOMSelection()?)?;
                    let (start, end) = RangePositions(range);
                    Some(text_iterator::PlainText(
                        ctx,
                        &start,
                        &end,
                        TextIteratorBehavior::default(),
                    ))
                })
                .unwrap_or_default();
        }
        let (Some(root), Some(current)) = (selection.RootEditableNodeId(), selection.Current())
        else {
            return Vec::new();
        };
        ReadNode(selection.Document(), root, |document, _, root| {
            document.TextControlInnerEditorRange(root, current.Start()..current.End())
        })
        .unwrap_or_default()
    }
    pub(crate) fn SelectionOffsets(&self) -> Option<(PlainTextRange, bool)> {
        let selection = self.Selection().Current()?;
        Some((
            PlainTextRange {
                start: i32::try_from(selection.Start()).ok()?,
                end: i32::try_from(selection.End()).ok()?,
            },
            selection.anchor <= selection.focus,
        ))
    }
    fn ControlLength(&self, root: u64) -> Option<i32> {
        ReadNode(self.Selection().Document(), root, |document, _, root| {
            i32::try_from(document.ControlValueUTF16(root).len()).ok()
        })?
    }
    pub(crate) fn RootEditableTextLength(&self) -> Option<i32> {
        let root = self.Selection().RootEditableNodeId()?;
        if self.Selection().Selections().ActiveControl().is_some() {
            self.ControlLength(root)
        } else {
            self.WithPositions(|ctx| EditableLength(ctx, root))
        }
    }
    pub(crate) fn RestoreSelection(
        &self,
        range: PlainTextRange,
        forward: bool,
        show_handle: bool,
    ) -> bool {
        if range.start < 0 || range.end < range.start {
            return false;
        }
        let Some(root) = self.Selection().RootEditableNodeId() else {
            return false;
        };
        if self.Selection().Selections().ActiveControl().is_none() {
            // Validate and resolve against one layout. Drop it before SetSelection
            // can run listeners or otherwise advance the lifecycle.
            let Some(range) = self.WithPositions(|ctx| {
                if range.end > EditableLength(ctx, root)? {
                    return None;
                }
                RangeForOffsets(ctx, root, range)
            }) else {
                return false;
            };
            return self.Selection().SetDOMRange(range, forward, show_handle);
        }
        if self
            .ControlLength(root)
            .is_none_or(|length| range.end > length)
        {
            return false;
        }
        let (start, end) = (range.start as usize, range.end as usize);
        self.Selection().Selections().Set(
            self.Selection().Document().borrow().GetDocument(),
            root,
            Selection {
                anchor: if forward { start } else { end },
                focus: if forward { end } else { start },
            },
        );
        self.Selection()
            .Selections()
            .SetSelectionHandlesVisible(show_handle);
        true
    }
    pub(crate) fn SetSelectionOffsets(
        &self,
        range: PlainTextRange,
        continuation: TypingContinuation,
    ) -> bool {
        let changed = self.RestoreSelection(range, true, self.IsHandleVisible());
        if changed && continuation == TypingContinuation::kEnd {
            self.edit.CloseTyping();
        }
        changed
    }
    pub(super) fn SelectComposition(&self, range: &PageCompositionRange) {
        if self.Selection().Selections().ActiveControl().is_none() {
            if let Some(range) = range.DOMRange() {
                self.Selection()
                    .SetDOMRange(range, true, self.IsHandleVisible());
            }
        } else if let Some(offsets) = range.PlainTextRange() {
            self.SetSelectionOffsets(offsets, TypingContinuation::kContinue);
        }
    }
}
