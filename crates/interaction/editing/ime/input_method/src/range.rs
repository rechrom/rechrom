//! The frame retains a single live DOM range for successive preedits.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! input_method_controller.h:189-194, input_method_controller.cc:368-371,
//! 506-516,896-904,1128-1141,1280-1292,1377-1415.
use super::frame::FrameComposition;
use dom::{DOMBoundaryPoint, DOMNodeType, DOMRangeHandle, DOMStaticRange};
use interaction_editing_core::core::editing::{
    editing_owners::{InteractionDocument, IsTextControl, ReadNode},
    editing_position_context::{EditingPositionContext, RangeOffsets, RangePositions},
    iterators::{text_iterator, text_iterator_behavior::TextIteratorBehavior},
    local_frame_selection::PageFrameSelection,
    plain_text_range::PlainTextRange,
};
use std::rc::Rc;

pub(super) struct PageCompositionRange {
    document: InteractionDocument,
    root: u64,
    range: DOMRangeHandle,
    frame: Option<Rc<PageFrameSelection>>,
}

impl FrameComposition<'_> {
    // Reuse the registered Range only within its document. A new editable
    // root needs its own offset origin even when the document is unchanged.
    pub(super) fn CompositionRangeForSelection(
        &self,
        existing: Option<Rc<PageCompositionRange>>,
    ) -> Option<Rc<PageCompositionRange>> {
        let (start, end) = self.edit.Ending()?;
        let selection = self.Selection();
        let owner = selection.Document();
        if !ReadNode(owner, start.node_id, |_, node, _| {
            node.Type() == DOMNodeType::kText
        })? {
            return None;
        }
        let root = selection.RootEditableNodeId()?;
        let range = if let Some(previous) = existing.filter(|r| Rc::ptr_eq(&r.document, owner)) {
            owner
                .borrow()
                .GetDocument()
                .SetRange(&previous.range, start, end)
                .ok()?;
            if previous.root == root {
                return Some(previous);
            }
            previous.range.clone()
        } else {
            owner
                .borrow_mut()
                .GetDocumentMut()
                .CreateRange(start, end)
                .ok()?
        };
        Some(Rc::new(PageCompositionRange {
            document: owner.clone(),
            root,
            range,
            frame: selection.Frame().cloned(),
        }))
    }
}

impl PageCompositionRange {
    pub(super) fn DOMRange(&self) -> Option<DOMStaticRange> {
        self.document.borrow().GetDocument().Range(&self.range)
    }

    fn ConnectedRange(&self) -> Option<DOMStaticRange> {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let range = document.Range(&self.range)?;
        [range.start, range.end]
            .iter()
            .all(|point| {
                document
                    .FindNodeById(point.node_id)
                    .is_some_and(|node| document.IsConnectedToDocument(node))
            })
            .then_some(range)
    }

    pub(super) fn IsActive(&self) -> bool {
        self.ConnectedRange()
            .is_some_and(|range| !range.Collapsed())
    }

    pub(super) fn RootEditableNodeId(&self) -> Option<u64> {
        self.ConnectedRange().map(|_| self.root)
    }

    pub(super) fn CollapseAtDocumentStart(&self) {
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        let point = DOMBoundaryPoint {
            node_id: document.Node(document.Root()).Id(),
            offset: 0,
        };
        let _ = document.SetRange(&self.range, point, point);
    }

    // Read the registered endpoints after the lifecycle update. The original
    // document must still own both the layout and the live range.
    fn WithDOMRange<T>(
        &self,
        read: impl FnOnce(&EditingPositionContext<'_>, DOMStaticRange) -> T,
    ) -> Option<T> {
        self.frame
            .as_ref()?
            .SelectionView()
            .WithEditingPositions(&self.document, |ctx| {
                self.DOMRange().map(|range| read(ctx, range))
            })?
    }

    fn ControlOffsets(&self) -> Option<std::ops::Range<usize>> {
        ReadNode(&self.document, self.root, |document, _, root| {
            let range = document.Range(&self.range)?;
            let start = document.TextControlInnerEditorOffset(root, range.start)?;
            let end = document.TextControlInnerEditorOffset(root, range.end)?;
            (start <= end).then_some(start..end)
        })?
    }

    pub(super) fn PlainTextRange(&self) -> Option<PlainTextRange> {
        if !IsTextControl(&self.document, self.root) {
            return self.WithDOMRange(|ctx, range| RangeOffsets(ctx, self.root, range))?;
        }
        let offsets = self.ControlOffsets()?;
        Some(PlainTextRange {
            start: offsets.start.try_into().ok()?,
            end: offsets.end.try_into().ok()?,
        })
    }

    pub(super) fn OriginalText(&self) -> Vec<u16> {
        if IsTextControl(&self.document, self.root) {
            let Some(offsets) = self.ControlOffsets() else {
                return Vec::new();
            };
            return ReadNode(&self.document, self.root, |document, _, root| {
                document.TextControlInnerEditorRange(root, offsets)
            })
            .unwrap_or_default();
        }
        self.WithDOMRange(|ctx, range| {
            let (start, end) = RangePositions(range);
            let mut behavior = TextIteratorBehavior::default();
            behavior.SetEmitsOriginalText(true);
            text_iterator::PlainText(ctx, &start, &end, behavior)
        })
        .unwrap_or_default()
    }

    pub(super) fn OriginalTextLength(&self) -> Option<i32> {
        let length = if IsTextControl(&self.document, self.root) {
            self.ControlOffsets()?.len()
        } else {
            self.WithDOMRange(|ctx, range| {
                let (start, end) = RangePositions(range);
                let mut behavior = TextIteratorBehavior::default();
                behavior.SetEmitsOriginalText(true);
                text_iterator::RangeLength(ctx, &start, &end, behavior)
            })?
        };
        length.try_into().ok()
    }
}
