//! Borrowed editing facts. The host supplies the resident implementation
//! after layout preparation. Only values survive the synchronous read.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/editing/frame_selection.cc:1049-1130,1307-1329,
//! plain_text_range.cc:59-205 and ime/input_method_controller.cc:563-598.
use dom::DOMStaticRange;
use layout::values::DOMSelection;

// UTF-16 offsets used by text iteration, frame editing and composition.
// Blink input_method_controller.cc:563-598 and typing_command.cc:402-448.
#[derive(Clone, Copy, Debug)]
pub struct PlainTextRange {
    pub start: i32,
    pub end: i32,
}
impl PlainTextRange {
    pub fn len(self) -> i32 {
        self.end - self.start
    }
}

/// The selection facts EventHandler::ShowNonLocatedContextMenu
/// (event_handler.cc:2239-2382) reads from FrameSelection; EventHandler
/// (`core/input/event_handler/nonlocated_context_menu.rs`) re-exports them.
#[derive(Clone, Copy, Default)]
pub struct NonLocatedSelectionFlags {
    pub is_range: bool,
    pub has_editable_root: bool,
    pub is_caret: bool,
}
/// A selection endpoint's absolute caret rect and writing direction
/// (event_handler.cc:153-165 MiddleSelectionCaret).
#[derive(Clone, Copy)]
pub struct NonLocatedCaret {
    pub absolute_rect: gfx::Rect,
    pub horizontal: bool,
}

#[derive(Clone, Copy, Default)]
pub struct NonLocatedSelection {
    pub flags: NonLocatedSelectionFlags,
    pub start: Option<NonLocatedCaret>,
    pub end: Option<NonLocatedCaret>,
    pub anchor: Option<u64>,
}

/// FrameSelection::SelectAll (frame_selection.cc:1049-1130).
pub struct SelectAllFacts {
    pub visible_selection_is_none: bool,
    pub hidden: bool,
    pub editable_root: Option<u64>,
    pub editable_root_is_empty: bool,
    pub shadow_root: Option<u64>,
    pub shadow_host: Option<u64>,
    pub document_element: Option<u64>,
    pub body: Option<u64>,
}

// Source editor_paragraph_separator.h; editor.h:233-238,263-264.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorParagraphSeparator {
    kIsDiv,
    kIsP,
}

/// Values read from the live context range after preparing layout. The block
/// identity is borrowed from that document, not a cloned editing model.
#[derive(Clone, Debug)]
pub struct TextFragmentContext<N> {
    pub richly_editable: bool,
    pub preserve_newlines: bool,
    pub enclosing_block_to_clone: Option<N>,
    pub default_paragraph_separator: EditorParagraphSeparator,
}

// Kept: commands and document marker groups share DOM ordering, even
// when a pointer hit originated in the flat tree.
pub trait IDOMPositionQuery {
    fn CompareDOMPositions(
        &self,
        a: layout::values::EditingPosition,
        b: layout::values::EditingPosition,
    ) -> Option<std::cmp::Ordering>;
}

// Kept: InputMethodController and typing commands resolve ranges against
// the same text iterator. Length queries do not allocate a text buffer.
pub trait ITextRangeQuery {
    fn SelectionRangeWithDirection(
        &self,
        selection: DOMSelection,
    ) -> Option<(DOMStaticRange, bool)>;
    fn SelectionOffsetsWithDirection(
        &self,
        root: u64,
        selection: DOMSelection,
    ) -> Option<(PlainTextRange, bool)>;
    fn RangeForOffsets(&self, root: u64, offsets: PlainTextRange) -> Option<DOMStaticRange>;
    fn RangeOffsets(&self, root: u64, range: DOMStaticRange) -> Option<PlainTextRange>;
    fn EditableLength(&self, root: u64) -> Option<i32>;
    fn PlainText(&self, range: DOMStaticRange) -> Vec<u16>;
    fn OriginalText(&self, range: DOMStaticRange) -> Vec<u16>;
    fn OriginalTextLength(&self, range: DOMStaticRange) -> usize;
    /// Borrow each rendered UTF-16 run until the visitor returns false.
    fn VisitRenderedText(&self, range: DOMStaticRange, visit: &mut dyn FnMut(&[u16]) -> bool);
}

// Kept: EventHandler borrows only keyboard menu positioning facts.
pub trait IContextMenuQuery {
    fn NonLocatedSelection(&self, selection: Option<DOMSelection>) -> Option<NonLocatedSelection>;
    fn ElementVisibleBoundsInLocalRoot(&self, node: u64) -> Option<gfx::Rect>;
    fn ElementOutlineRectsInRootFrame(&self, node: u64) -> Option<Vec<gfx::Rect>>;
}

// Kept: the host installs one implementation for this document and layout read.
pub trait IEditingPositionQuery:
    ITextRangeQuery + IContextMenuQuery + crate::markers::IMarkerGeometryQuery
{
    /// Lend the flat tree and its DOM counterpart from one layout.
    fn WithMovement(
        &self,
        settings: &crate::movement::InteractionTextSettings,
        read: &mut dyn FnMut(
            &dyn crate::movement::ISelectionMovementQuery,
            &dyn crate::deletion::IDeletionQuery,
        ),
    );
    fn CompositionMarkers(&self) -> &dyn crate::markers::ICompositionMarkerQuery;
    fn StructuralPositions(&self) -> &dyn crate::structural::IStructuralPositionQuery;
    fn Paragraphs(&self) -> &dyn crate::structural::IParagraphQuery;
    fn Replacement(&self) -> &dyn crate::structural::IReplacementQuery;
    fn StyleRanges(&self) -> &dyn crate::structural::IStyleRangeQuery;
    /// The locale is borrowed for the duration of this flat-tree traversal.
    fn WithFlatTree(
        &self,
        locale: &text_break::word_break_iterator::TextBreakLocale,
        read: &mut dyn FnMut(&dyn super::IFlatTreeQuery),
    );
    fn IsEnclosingBlock(&self, node: u64) -> bool;
    fn CaretWritingMode(&self, node: u64) -> Option<foundation::WritingMode>;
    fn EditableLinkAtCaret(&self, selection: DOMSelection) -> Option<DOMSelection>;
    fn CanEditRichly(&self, selection: Option<DOMSelection>) -> bool;
    fn SelectionHasFocus(&self, selection: Option<DOMSelection>, focused: Option<u64>) -> bool;
    fn SelectAllFacts(
        &self,
        selection: Option<DOMSelection>,
        focused: Option<u64>,
    ) -> SelectAllFacts;
    fn SelectedTextForClipboard(
        &self,
        selection: DOMSelection,
        include_image_alt_text: bool,
    ) -> Vec<u16>;
    fn FindEventTargetForClipboardEvent(
        &self,
        selection: Option<DOMSelection>,
        focused: Option<u64>,
        has_focus: bool,
    ) -> Option<u64>;
    fn FragmentFromTextContext(
        &self,
        selection: DOMSelection,
        separator: EditorParagraphSeparator,
    ) -> Option<TextFragmentContext<u64>>;
}
