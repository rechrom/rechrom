//! Call-scoped leaves for the source structural commands. Each command holds
//! the frame's Document (`EditingDocument`: the live document owner and the
//! synchronous DOMMutation emitter), reads it concretely and applies its
//! elementary commands to CompositeEditCommand's undo owner; this module
//! supplies only the frame's lifecycle and marker owner, and the style,
//! visible-position and selection leaves that still read facade owners.
#[allow(unused_imports)]
use crate::core::editing::position::{PositionDOM as _, PositionTree as _};
use super::*;
mod paragraph_edit;
mod positions;
mod replacement;
mod replacement_apply_style;
mod replacement_style;
pub(super) use paragraph_edit::ApplyParagraphEdit;
pub use paragraph_edit::MovingParagraphHost;
pub use replacement::FragmentPreparationContext;
mod style_commands;
mod style_declarations;
use foundation::QualifiedName;
use crate::core::editing::{
    commands::{
        apply_style_command::{ApplyStyleContext, CaretStyleContext, IApplyStyleEngine, StyleApplication},
        text_insertion::{InsertedText, TextInsertionContext},
        whitespace_rebalance::{IWhitespaceRebalanceEngine, WhitespaceEdit, WhitespaceRebalanceMode},
        paragraph_move::{
            IParagraphMoveEngine, MovedParagraph, ParagraphCloneContext, ParagraphMoveContext,
        },
        selection_deletion::{
            ISelectionDeletionEngine, SelectionDeletionContext, SelectionDeletionOptions,
            SelectionDeletionResult,
        },
        editing_document::{EditingAttributeValue as CommandAttributeValue, EditingDocument},
        paragraph_break::{IParagraphBreakEngine, ParagraphBreak, ParagraphExit},
        paragraph_editing_context::{EditResult, EditingAborted},
        simple_edit_commands::{
            InsertNodeBeforeCommand, RemoveNodeCommand, SetNodeAttributeCommand,
            SimpleEditCommand,
        },
    },
    position::{Position, PositionAnchorType, PositionDOM, PositionTree},
};
use layout::values::EditingPositionAnchorType;
pub(super) use replacement::ApplyReplacement;
pub(super) use style_commands::ExecuteStyle;

/// The Document members outside the DOM arena, for the commands' Document:
/// the frame's editing lifecycle barrier and the Document's marker
/// controller with the selection state and paint invalidation it feeds.
pub(crate) struct FrameEditingLifecycle {
    frame: std::rc::Weak<PageFrameSelection>,
    selections: Rc<SelectionState>,
    markers: Option<crate::core::editing::local_frame_selection::CompositionMarkerOwner>,
}
impl FrameEditingLifecycle {
    pub(crate) fn HasFrame(&self) -> bool {
        self.frame.upgrade().is_some()
    }
    pub(crate) fn UpdateStyleAndLayout(&self) {
        if let Some(frame) = self.frame.upgrade() {
            frame.PrepareEditing();
        }
    }
    pub(crate) fn MoveMarkers(&self, from: u64, length: usize, to: u64) {
        if let Some(markers) = &self.markers {
            let (ranges, invalidated) = markers.MoveMarkers(from, length, to);
            self.selections.SetDocumentCompositionMarkers(ranges);
            if let Some(frame) = self.frame.upgrade() {
                for node in invalidated {
                    frame.InvalidateCompositionMarkerPaint(node);
                }
            }
        }
    }
}

/// The frame owners the remaining leaves read beside the commands' Document.
struct CommandDOM {
    document: InteractionDocument,
    editing: Rc<EditingDocument>,
    frame: std::rc::Weak<PageFrameSelection>,
    editor: Rc<NativeEditorState>,
}
impl CommandDOM {
    fn Alive(&self) -> bool {
        self.editing.Alive()
    }
    /// The layout update may detach the frame or replace the document.
    /// Lend positions only while this command's original document is active.
    fn WithPositions<T>(
        &self,
        read: impl FnOnce(&crate::core::editing::editing_position_context::EditingPositionContext<'_>) -> T,
    ) -> Option<T> {
        if !self.Alive() {
            return None;
        }
        self.frame.upgrade()?.SelectionView().WithEditingPositions(&self.document, |ctx| {
            self.Alive().then(|| read(ctx))
        })?
    }

    fn Read<T>(
        &self,
        node: u64,
        read: impl FnOnce(&dom::Document, &dom::persistent_document::DOMNode, usize) -> T,
    ) -> Option<T> {
        self.editing.Read(node, read)
    }
    fn Native(position: &Position<u64>) -> Option<EditingPosition> {
        Some(EditingPosition::WithAnchor(
            *position.AnchorNode()?,
            position.OffsetInAnchor(),
            match position.AnchorType() {
                PositionAnchorType::OffsetInAnchor => EditingPositionAnchorType::OffsetInAnchor,
                PositionAnchorType::BeforeAnchor => EditingPositionAnchorType::BeforeAnchor,
                PositionAnchorType::AfterAnchor => EditingPositionAnchorType::AfterAnchor,
                PositionAnchorType::AfterChildren => EditingPositionAnchorType::AfterChildren,
            },
        ))
    }
    fn Source(position: EditingPosition) -> Position<u64> {
        let Some(node) = position.node_id else {
            return Position::default();
        };
        match position.anchor {
            EditingPositionAnchorType::OffsetInAnchor => Position::new(node, position.offset),
            EditingPositionAnchorType::BeforeAnchor => Position::BeforeNode(node),
            EditingPositionAnchorType::AfterAnchor => Position::AfterNode(node),
            EditingPositionAnchorType::AfterChildren => Position::AfterChildren(node),
        }
    }
    fn CreateQualified(&self, tag: &QualifiedName) -> u64 {
        self.editing.CreateQualified(tag)
    }
    fn CreateText(&self, text: &[u16]) -> u64 {
        self.editing.CreateText(text)
    }
}

pub struct StructuralCommand<'a> {
    dom: CommandDOM,
    composite: &'a Rc<CompositeEditCommand<ImeTypingSelection>>,
    deletion: Option<&'a dyn ISelectionDeletionEngine>,
    apply_style: Option<&'a dyn IApplyStyleEngine>,
    paragraph_move: Option<&'a dyn IParagraphMoveEngine>,
    whitespace: Option<&'a dyn IWhitespaceRebalanceEngine>,
    paragraph_break: Option<&'a dyn IParagraphBreakEngine>,
}
impl StructuralCommand<'_> {
    pub fn InsertBreak(&self, request: ParagraphBreak<'_>) -> EditResult<Position<u64>> {
        self.paragraph_break.ok_or(EditingAborted)?.Insert(self, request)
    }

    pub fn RebalanceWhitespace(&self, edit: WhitespaceEdit<'_>) -> EditResult {
        self.whitespace.ok_or(EditingAborted)?.Rebalance(self, edit)
    }

    pub fn MoveParagraph(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
        destination: &Position<u64>,
        source_block: u64,
    ) -> EditResult<MovedParagraph> {
        let engine = self.paragraph_move.ok_or(EditingAborted)?;
        engine.MoveNodes(ParagraphMoveContext {
            command: self,
            start,
            end,
            destination,
            source_block,
        })
    }

    pub fn MoveParagraphWithClones(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
        block: u64,
        outer: u64,
    ) -> EditResult {
        let engine = self.paragraph_move.ok_or(EditingAborted)?;
        engine.MoveWithClones(ParagraphCloneContext {
            command: self,
            start,
            end,
            block,
            outer,
        })
    }

    /// A nested deletion shares this command's document and undo owner.
    pub fn DeleteSelection(
        &self,
        (start, end): (Position<u64>, Position<u64>),
        options: SelectionDeletionOptions,
    ) -> SelectionDeletionResult {
        let engine = self.deletion.ok_or(EditingAborted)?;
        engine.Delete(SelectionDeletionContext {
            command: self,
            start,
            end,
            options,
        })
    }

    fn Apply(&self, command: Rc<dyn SimpleEditCommand>) -> EditResult {
        self.composite.ApplyCommandToComposite(command)
    }
}
impl PositionTree for StructuralCommand<'_> {
    type Node = u64;
    fn Parent(&self, n: &u64) -> Option<u64> {
        PositionTree::Parent(&*self.dom.editing, n)
    }
    fn ChildAt(&self, n: &u64, i: usize) -> Option<u64> {
        PositionTree::ChildAt(&*self.dom.editing, n, i)
    }
    fn ChildCount(&self, n: &u64) -> usize {
        PositionTree::ChildCount(&*self.dom.editing, n)
    }
    fn NodeIndex(&self, n: &u64) -> usize {
        PositionTree::NodeIndex(&*self.dom.editing, n)
    }
    fn PreviousSibling(&self, n: &u64) -> Option<u64> {
        PositionTree::PreviousSibling(&*self.dom.editing, n)
    }
    fn NextSibling(&self, n: &u64) -> Option<u64> {
        PositionTree::NextSibling(&*self.dom.editing, n)
    }
    fn IsText(&self, n: &u64) -> bool {
        PositionTree::IsText(&*self.dom.editing, n)
    }
    fn CharacterDataLength(&self, n: &u64) -> Option<usize> {
        PositionTree::CharacterDataLength(&*self.dom.editing, n)
    }
}
impl PositionDOM for StructuralCommand<'_> {
    fn EditingIgnoresContent(&self, n: &u64) -> bool {
        PositionDOM::EditingIgnoresContent(&*self.dom.editing, n)
    }
    fn IsDisplayInsideTable(&self, n: &u64) -> bool {
        PositionDOM::IsDisplayInsideTable(&*self.dom.editing, n)
    }
    fn IsConnected(&self, n: &u64) -> bool {
        PositionDOM::IsConnected(&*self.dom.editing, n)
    }
    fn DocumentIdentity(&self, n: &u64) -> u128 {
        PositionDOM::DocumentIdentity(&*self.dom.editing, n)
    }
    fn LastDOMOffsetForEditing(&self, n: &u64) -> usize {
        PositionDOM::LastDOMOffsetForEditing(&*self.dom.editing, n)
    }
}
impl StructuralCommand<'_> {
    pub fn GetDocument(&self) -> &Rc<EditingDocument> {
        &self.dom.editing
    }
    pub(crate) fn ApplyCommandToComposite(&self, command: Rc<dyn SimpleEditCommand>) -> EditResult {
        self.Apply(command)
    }
    pub fn CaptureStyle(&self, position: &Position<u64>, in_effect: bool) -> EditResult<NativeEditingStyle> {
        use cssom::editing_style::EditingStyleOperation as Op;
        let frame = self.dom.frame.upgrade().ok_or(EditingAborted)?;
        let style = frame
            .EditingStyle(Op::Capture {
                node_id: position.ComputeContainerNode(self).ok_or(EditingAborted)?,
                in_effect,
            })
            .map_err(|_| EditingAborted)?;
        let mut style = NativeEditingStyle::new(style);
        if in_effect {
            let mut current = position.AnchorNode().copied();
            while let Some(node) = current {
                if let Some((name, tag)) = self
                    .dom
                    .Read(node, |_, node, _| {
                        (node.Type() == DOMNodeType::kElement
                            && node.Namespace() == dom::DOMNamespace::kHTML)
                            .then(|| (node.Name().to_owned(), node.TagQName().clone()))
                    })
                    .flatten()
                {
                    if let Some((property, value)) = NativeEditingStyle::HtmlEquivalent(&name) {
                        style.RecordOriginalHtmlEquivalentTag(property, value, tag);
                    }
                }
                if !self.Editable(node) {
                    break;
                }
                current = self.Parent(&node);
            }
        }
        Ok(style)
    }
    /// Snapshot the retained style before layout or a synchronous edit
    /// can update the frame editor.
    pub fn TypingStyle(&self) -> Option<NativeEditingStyle> {
        self.dom.editor.TypingStyle().map(|style| style.borrow().clone())
    }

    pub fn EndingPositions(&self) -> (Position<u64>, Position<u64>) {
        let selection = self.composite.EndingSelection().0;
        (CommandDOM::Source(selection.anchor), CommandDOM::Source(selection.focus))
    }

    pub fn MergeTypingStyle(&self, mut style: NativeEditingStyle) -> EditResult<NativeEditingStyle> {
        use cssom::editing_style::EditingStyleOperation as Op;
        let frame = self.dom.frame.upgrade().ok_or(EditingAborted)?;
        if let Some(typing) = self.TypingStyle() {
            style.declaration = frame
                .EditingStyle(Op::Merge {
                    base: style.declaration,
                    override_style: typing.declaration,
                })
                .map_err(|_| EditingAborted)?;
            for (property, value, tag) in typing.original_html_equivalent_tags {
                style.RecordOriginalHtmlEquivalentTag(property, value, tag);
            }
        }
        Ok(style)
    }
    pub fn PrepareStyle(
        &self,
        style: &NativeEditingStyle,
        position: &Position<u64>,
    ) -> EditResult<Option<NativeEditingStyle>> {
        self.PrepareOwnedStyle(style.clone(), position)
    }

    pub fn PrepareOwnedStyle(
        &self,
        mut result: NativeEditingStyle,
        position: &Position<u64>,
    ) -> EditResult<Option<NativeEditingStyle>> {
        result.declaration = self
            .dom
            .frame
            .upgrade()
            .ok_or(EditingAborted)?
            .EditingStyle(cssom::editing_style::EditingStyleOperation::Prepare {
                node_id: position.ComputeContainerNode(self).ok_or(EditingAborted)?,
                declaration: result.declaration,
            })
            .map_err(|_| EditingAborted)?;
        Ok((!result.declaration.SourceTextValue().empty()).then_some(result))
    }
    pub fn RemoveStyleAddedByElement(
        &self,
        style: &NativeEditingStyle,
        element: u64,
    ) -> EditResult<NativeEditingStyle> {
        let mut result = style.clone();
        result.declaration = self
            .dom
            .frame
            .upgrade()
            .ok_or(EditingAborted)?
            .EditingStyle(
                cssom::editing_style::EditingStyleOperation::RemoveStyleAddedByElement {
                    node_id: element,
                    declaration: style.declaration.clone(),
                },
            )
            .map_err(|_| EditingAborted)?;
        Ok(result)
    }
    pub fn SetTypingStyle(&self, style: Option<NativeEditingStyle>) {
        self.dom
            .editor
            .SetTypingStyle(style.map(|s| Rc::new(RefCell::new(s))));
    }
    /// Apply a resolved style inside this composite command. The caller
    /// keeps ownership of selection publication and the input event.
    pub fn ApplyStyle(
        &self,
        operation: StyleApplication,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult {
        self.apply_style.ok_or(EditingAborted)?.Apply(ApplyStyleContext {
            command: self,
            operation,
            start,
            end,
        })
    }

    /// Paragraph moves and splits preserve the difference at the new caret.
    pub fn ApplyPreservedStyle(
        &self,
        style: Option<&NativeEditingStyle>,
        position: &mut Position<u64>,
    ) -> EditResult {
        if !style::editing_style::ENABLED {
            return Ok(());
        }
        if let Some(style) = style {
            if let Some(prepared) = self.PrepareStyle(style, position)? {
                let engine = self.apply_style.ok_or(EditingAborted)?;
                *position = engine.ApplyAtCaret(CaretStyleContext {
                    command: self,
                    style: prepared,
                    position,
                })?;
            }
        }
        Ok(())
    }

    pub fn OriginalPlainText(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult<Vec<u16>> {
        let start = start.ToOffsetInAnchor(self);
        let end = end.ToOffsetInAnchor(self);
        use crate::core::editing::iterators::{
            text_iterator, text_iterator_behavior::TextIteratorBehavior,
        };
        if start.IsNull() || end.IsNull() {
            return Err(EditingAborted);
        }
        self.dom
            .WithPositions(|ctx| {
                let mut behavior = TextIteratorBehavior::default();
                behavior.SetEmitsOriginalText(true);
                text_iterator::PlainText(ctx, &start, &end, behavior)
            })
            .ok_or(EditingAborted)
    }
    pub fn SetStartingSelection(&self, start: &Position<u64>, end: &Position<u64>) {
        let selection = self.composite.StartingSelection().0;
        let forward = self
            .Compare(
                &CommandDOM::Source(selection.anchor),
                &CommandDOM::Source(selection.focus),
            )
            .is_none_or(|order| order != std::cmp::Ordering::Greater);
        let (anchor, focus) = if forward { (start, end) } else { (end, start) };
        if let Some(selection) = self.CanonicalSelection(anchor, focus) {
            self.composite.SetStartingSelection(ImeTypingSelection(selection));
        }
    }
    pub fn Track(&self, p: &Position<u64>) -> EditResult<DOMRangeHandle> {
        let p = p.ToOffsetInAnchor(self);
        let point = DOMBoundaryPoint {
            node_id: *p.AnchorNode().ok_or(EditingAborted)?,
            offset: p.OffsetInAnchor(),
        };
        self.dom
            .document
            .borrow_mut()
            .GetDocumentMut()
            .CreateRange(point, point)
            .map_err(|_| EditingAborted)
    }
    pub fn Tracked(&self, p: &DOMRangeHandle) -> Position<u64> {
        self.dom
            .document
            .borrow()
            .GetDocument()
            .Range(p)
            .map_or_else(Position::default, |range| {
                Position::new(range.start.node_id, range.start.offset)
            })
    }
    pub fn CreateDefaultParagraphElement(&self) -> EditResult<u64> {
        self.CreateElement(
            crate::core::editing::editor::DefaultParagraphElementTag(
                self.dom.editor.DefaultParagraphSeparator(),
            ),
        )
    }
    pub fn SetEndingPosition(&self, p: &Position<u64>) {
        if let Some(position) = CommandDOM::Native(p) {
            let selection = ImeTypingSelection(DOMSelection {
                anchor: position,
                focus: position,
                affinity: EditingTextAffinity::Downstream,
            });
            self.composite.SetEndingSelection(selection.clone());
            if foundation::RuntimeEnabledFeatures::EditingUseDomPositionApiEnabled() {
                self.composite.SetEndingDomSelection(selection);
            }
        }
    }
}
fn Context<'a>(
    host: &'a Host<'_, '_>,
    command: &'a Rc<CompositeEditCommand<ImeTypingSelection>>,
) -> StructuralCommand<'a> {
    let frame = Rc::downgrade(host.commands.selection.frame.as_ref().unwrap());
    let lifecycle = Rc::new(FrameEditingLifecycle {
        frame: frame.clone(),
        selections: host.commands.selection.selections.clone(),
        markers: host.commands.selection.editor.ime_typing.CurrentMarkerOwner(),
    });
    StructuralCommand {
        dom: CommandDOM {
            document: host.commands.selection.document.clone(),
            editing: Rc::new(EditingDocument::new(
                host.commands.selection.document.clone(),
                host.commands.emit.clone(),
                lifecycle,
            )),
            frame,
            editor: host.commands.selection.editor.ime_typing.editor.clone(),
        },
        composite: command,
        deletion: host.commands.dispatcher.SelectionDeletionEngine(),
        apply_style: host.commands.dispatcher.ApplyStyleEngine(),
        paragraph_move: host.commands.dispatcher.ParagraphMoveEngine(),
        whitespace: host.commands.dispatcher.WhitespaceRebalanceEngine(),
        paragraph_break: host.commands.dispatcher.ParagraphBreakEngine(),
    }
}
fn End(ctx: &StructuralCommand, p: Position<u64>) -> Option<ImeTypingSelection> {
    let p = CommandDOM::Native(&p)?;
    ctx.SetEndingPosition(&CommandDOM::Source(p));
    Some(ImeTypingSelection(DOMSelection {
        anchor: p,
        focus: p,
        affinity: EditingTextAffinity::Downstream,
    }))
}
pub(super) fn InsertRun(
    host: &Host<'_, '_>,
    engine: &dyn ITextInsertionEngine,
    run: TypingText<'_>,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    rebalance_all: bool,
) -> Option<ImeTypingSelection> {
    let ctx = Context(host, command);
    let range = host.Range(run.selection)?;
    let InsertedText { start, end } = engine.Insert(TextInsertionContext {
        command: &ctx,
        start: Position::new(range.start.node_id, range.start.offset),
        end: Position::new(range.end.node_id, range.end.offset),
        text: run.text,
        whitespace: if rebalance_all {
            WhitespaceRebalanceMode::All
        } else {
            WhitespaceRebalanceMode::Edges
        },
        incremental: run.incremental,
        echo: run.echo,
    }).ok()?;
    let start = CommandDOM::Native(&start)?;
    let end = CommandDOM::Native(&end)?;
    *host.commands.ending.borrow_mut() = Some((
        DOMBoundaryPoint {
            node_id: start.node_id?,
            offset: start.offset,
        },
        DOMBoundaryPoint {
            node_id: end.node_id?,
            offset: end.offset,
        },
    ));
    Some(ImeTypingSelection(DOMSelection {
        anchor: end,
        focus: end,
        affinity: EditingTextAffinity::Downstream,
    }))
}
pub(super) fn Delete(
    host: &Host<'_, '_>,
    selection: &ImeTypingSelection,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    smart: bool,
) -> Option<ImeTypingSelection> {
    DeleteWithExpansion(host, selection, command, smart, false)
}
pub(super) fn DeleteWithExpansion(
    host: &Host<'_, '_>,
    selection: &ImeTypingSelection,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    smart: bool,
    expand: bool,
) -> Option<ImeTypingSelection> {
    let context = Context(host, command);
    let ending = context
        .DeleteSelection(
            (
                CommandDOM::Source(selection.0.anchor),
                CommandDOM::Source(selection.0.focus),
            ),
            SelectionDeletionOptions {
                smart_delete: smart,
                expand_for_special: expand,
                ..Default::default()
            },
        )
        .ok()?;
    End(&context, ending)
}
pub(super) fn Paragraph(
    host: &Host<'_, '_>,
    selection: &ImeTypingSelection,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    line_break: bool,
) -> Option<ImeTypingSelection> {
    let ctx = Context(host, command);
    let anchor = CommandDOM::Source(selection.0.anchor);
    let focus = CommandDOM::Source(selection.0.focus);
    let request = if line_break {
        ParagraphBreak::Line(anchor, focus)
    } else {
        ParagraphBreak::Paragraph(anchor, focus)
    };
    End(&ctx, ctx.InsertBreak(request).ok()?)
}
pub(super) fn QuotedParagraph(
    host: &Host<'_, '_>,
    selection: &ImeTypingSelection,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
) -> Option<ImeTypingSelection> {
    let ctx = Context(host, command);
    let position = ctx.paragraph_break?.InsertInQuote(
        &ctx,
        CommandDOM::Source(selection.0.anchor),
        CommandDOM::Source(selection.0.focus),
    ).ok()?;
    match position {
        Some(position) => End(&ctx, position),
        None => Some(selection.clone()),
    }
}
pub(super) fn SelectionStartsInTableStructure(
    host: &Host<'_, '_>,
    selection: &ImeTypingSelection,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
) -> bool {
    let ctx = Context(host, command);
    // typing_command.cc:837-852. Choose the ordinary typing path before
    // dispatching the newline if the selection starts in a table.
    let anchor = CommandDOM::Source(selection.0.anchor);
    let focus = CommandDOM::Source(selection.0.focus);
    let start = if ctx.Compare(&anchor, &focus) == Some(std::cmp::Ordering::Greater) {
        focus
    } else {
        anchor
    };
    let root = start.AnchorNode().and_then(|node| ctx.RootEditable(*node));
    let mut node = start.AnchorNode().copied();
    while let Some(current) = node {
        if (root.is_none() || ctx.Editable(current)) && ctx.NodeFacts(current).table_structure {
            return true;
        }
        if Some(current) == root {
            break;
        }
        node = ctx.Parent(&current);
    }
    false
}

impl StructuralCommand<'_> {
    pub fn ExitEmptyParagraph(&self, position: &Position<u64>, kind: ParagraphExit) -> EditResult<bool> {
        self.paragraph_break.ok_or(EditingAborted)?.ExitEmpty(self, position, kind)
    }

    pub fn SetFrameSelectionBeforeRootRemoval(&self, position: &Position<u64>) {
        if let Some(position) = CommandDOM::Native(position) {
            if let Some(frame) = self.dom.frame.upgrade() {
                frame.SetSelection(Some(DOMSelection {anchor:position, focus:position, affinity:EditingTextAffinity::Downstream}), SetSelectionOptions {is_directional:self.composite.SelectionIsDirectional(), ..Default::default()});
            }
        }
    }
}

pub(super) fn RawDeletionSelection(
    selection: &ImeTypingSelection,
) -> crate::core::editing::visible_selection::VisibleSelection<u64> {
    crate::core::editing::visible_selection::VisibleSelection {
        anchor: CommandDOM::Source(selection.0.anchor),
        focus: CommandDOM::Source(selection.0.focus),
        affinity: if selection.0.affinity == EditingTextAffinity::Upstream {
            crate::core::editing::position::TextAffinity::Upstream
        } else {
            crate::core::editing::position::TextAffinity::Downstream
        },
    }
}
pub(super) fn DeletionAtCaret(
    host: &Host<'_, '_>,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    edit: impl FnOnce(&StructuralCommand, &Position<u64>) -> EditResult<bool>,
) -> EditResult<bool> {
    let context = Context(host, command);
    let ending = command.EndingSelection();
    if ending.0.anchor != ending.0.focus {
        return Ok(false);
    }
    let position = CommandDOM::Source(ending.0.anchor);
    edit(&context, &position)
}
