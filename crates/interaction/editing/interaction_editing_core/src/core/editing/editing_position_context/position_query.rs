//! Native position provider over Blink's existing EditingPositionContext.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/editing/ime/input_method_controller.cc:563-598,1358-1415,
//! core/editing/editor.cc:705-713 and core/input/event_handler.cc:2226-2382.
use super::{compare_positions, SourcePosition};
use super::{EditingPositionContext, RangeForOffsets, RangeOffsets, RangePositions};
use crate::core::editing::{
    iterators::{text_iterator, text_iterator_behavior::TextIteratorBehavior},
    position::Position,
};
use dom::{DOMStaticRange, Document};
use interaction_query::positions::{
    EditorParagraphSeparator, IContextMenuQuery, IEditingPositionQuery, ITextRangeQuery,
    NonLocatedSelection, PlainTextRange, SelectAllFacts, TextFragmentContext,
};
use interaction_query::structural::{
    IParagraphQuery, IReplacementQuery, IStructuralPositionQuery, IStyleRangeQuery,
};
use layout::{
    result::LayoutOutput,
    values::{
        DOMSelection, EditingPosition, EditingPositionWithAffinity as Caret, EditingTextAffinity,
    },
};

pub fn WithEditingPositionQuery(
    document: &Document,
    layout: LayoutOutput<'_>,
    read: &mut dyn FnMut(&dyn IEditingPositionQuery),
) {
    let _lifecycle = document.Lifecycle().DisallowTransition();
    read(&EditingPositionContext::ForLayout(document, layout));
}

impl interaction_query::positions::IDOMPositionQuery for EditingPositionContext<'_> {
    fn CompareDOMPositions(
        &self,
        a: EditingPosition,
        b: EditingPosition,
    ) -> Option<std::cmp::Ordering> {
        let source = |position| {
            SourcePosition(Caret {
                position,
                affinity: EditingTextAffinity::Downstream,
            })
            .position
        };
        compare_positions::CompareDOMPositions(&self.Dom(), &source(a), &source(b))
    }
}

impl ITextRangeQuery for EditingPositionContext<'_> {
    fn SelectionRangeWithDirection(
        &self,
        selection: DOMSelection,
    ) -> Option<(DOMStaticRange, bool)> {
        self.SelectionRangeWithDirection(selection)
    }
    fn SelectionOffsetsWithDirection(
        &self,
        root: u64,
        selection: DOMSelection,
    ) -> Option<(PlainTextRange, bool)> {
        self.SelectionOffsetsWithDirection(root, selection)
    }
    fn RangeForOffsets(&self, root: u64, offsets: PlainTextRange) -> Option<DOMStaticRange> {
        RangeForOffsets(self, root, offsets)
    }
    fn RangeOffsets(&self, root: u64, range: DOMStaticRange) -> Option<PlainTextRange> {
        RangeOffsets(self, root, range)
    }
    fn EditableLength(&self, root: u64) -> Option<i32> {
        text_iterator::RangeLength(
            self,
            &Position::FirstPositionInNode(root),
            &Position::LastPositionInNode(self, &root),
            TextIteratorBehavior::AllVisiblePositionsRangeLengthBehavior(),
        )
        .try_into()
        .ok()
    }
    fn PlainText(&self, range: DOMStaticRange) -> Vec<u16> {
        let (start, end) = RangePositions(range);
        text_iterator::PlainText(self, &start, &end, TextIteratorBehavior::default())
    }
    fn OriginalText(&self, range: DOMStaticRange) -> Vec<u16> {
        let (start, end) = RangePositions(range);
        let mut behavior = TextIteratorBehavior::default();
        behavior.SetEmitsOriginalText(true);
        text_iterator::PlainText(self, &start, &end, behavior)
    }
    fn VisitRenderedText(&self, range: DOMStaticRange, visit: &mut dyn FnMut(&[u16]) -> bool) {
        let (start, end) = RangePositions(range);
        let mut behavior = TextIteratorBehavior::default();
        behavior.SetEmitsOriginalText(false);
        let mut text = text_iterator::TextIterator::new(self, &start, &end, behavior);
        while !text.AtEnd() {
            if !visit(text.GetTextState().CurrentRun()) {
                break;
            }
            text.Advance();
        }
    }
    fn OriginalTextLength(&self, range: DOMStaticRange) -> usize {
        let (start, end) = RangePositions(range);
        let mut behavior = TextIteratorBehavior::default();
        behavior.SetEmitsOriginalText(true);
        text_iterator::RangeLength(self, &start, &end, behavior)
    }
}

impl IContextMenuQuery for EditingPositionContext<'_> {
    fn NonLocatedSelection(&self, selection: Option<DOMSelection>) -> Option<NonLocatedSelection> {
        self.NonLocatedSelection(selection)
    }
    fn ElementVisibleBoundsInLocalRoot(&self, node: u64) -> Option<gfx::Rect> {
        self.ElementVisibleBoundsInLocalRoot(node)
    }
    fn ElementOutlineRectsInRootFrame(&self, node: u64) -> Option<Vec<gfx::Rect>> {
        self.ElementOutlineRectsInRootFrame(node)
    }
}

impl IEditingPositionQuery for EditingPositionContext<'_> {
    fn WithMovement(
        &self,
        settings: &interaction_query::movement::InteractionTextSettings,
        read: &mut dyn FnMut(
            &dyn interaction_query::movement::ISelectionMovementQuery,
            &dyn interaction_query::deletion::IDeletionQuery,
        ),
    ) {
        let dom = self.ForSelection(settings);
        read(&dom.Flat(), &dom);
    }
    fn CompositionMarkers(&self) -> &dyn interaction_query::markers::ICompositionMarkerQuery {
        self
    }
    fn StructuralPositions(&self) -> &dyn IStructuralPositionQuery {
        self
    }
    fn Paragraphs(&self) -> &dyn IParagraphQuery {
        self
    }
    fn Replacement(&self) -> &dyn IReplacementQuery {
        self
    }
    fn StyleRanges(&self) -> &dyn IStyleRangeQuery {
        self
    }

    fn WithFlatTree(
        &self,
        locale: &text_break::word_break_iterator::TextBreakLocale,
        read: &mut dyn FnMut(&dyn interaction_query::IFlatTreeQuery),
    ) {
        read(&self.FlatWithLocale(locale));
    }

    fn IsEnclosingBlock(&self, node: u64) -> bool {
        self.IsEnclosingBlock(&node)
    }
    fn CaretWritingMode(&self, node: u64) -> Option<foundation::WritingMode> {
        self.LayoutCaretFacts(&node).map(|facts| facts.writing_mode)
    }
    fn EditableLinkAtCaret(&self, selection: DOMSelection) -> Option<DOMSelection> {
        self.EditableLinkAtCaret(selection)
    }
    fn CanEditRichly(&self, selection: Option<DOMSelection>) -> bool {
        self.CanEditRichly(selection)
    }
    fn SelectionHasFocus(&self, selection: Option<DOMSelection>, focused: Option<u64>) -> bool {
        self.SelectionHasFocus(selection, focused)
    }
    fn SelectAllFacts(
        &self,
        selection: Option<DOMSelection>,
        focused: Option<u64>,
    ) -> SelectAllFacts {
        self.SelectAllFacts(selection, focused)
    }
    fn SelectedTextForClipboard(
        &self,
        selection: DOMSelection,
        include_image_alt_text: bool,
    ) -> Vec<u16> {
        self.SelectedTextForClipboard(selection, include_image_alt_text)
    }
    fn FindEventTargetForClipboardEvent(
        &self,
        selection: Option<DOMSelection>,
        focused: Option<u64>,
        has_focus: bool,
    ) -> Option<u64> {
        self.FindEventTargetForClipboardEvent(selection, focused, has_focus)
    }
    fn FragmentFromTextContext(
        &self,
        selection: DOMSelection,
        separator: EditorParagraphSeparator,
    ) -> Option<TextFragmentContext<u64>> {
        self.FragmentFromTextContext(selection, separator)
    }
}
