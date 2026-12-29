//! Call-scoped leaves for the source structural commands. Each command holds
//! the frame's Document (`EditingDocument`: the live document owner and the
//! synchronous DOMMutation emitter), reads it concretely and applies its
//! elementary commands to CompositeEditCommand's undo owner; this module
//! supplies only the frame's lifecycle and marker owner, and the style,
//! visible-position and selection leaves that still read facade owners.
#[allow(unused_imports)]
use crate::core::editing::position::{PositionDOM as _, PositionTree as _};
use super::*;
mod list_indent;
mod replacement;
mod replacement_apply_style;
mod replacement_style;
pub(super) use list_indent::ApplyListIndent;
pub(crate) use list_indent::MovingParagraphHost;
pub(crate) use replacement::FragmentPreparation;
mod link_format;
mod style_commands;
use foundation::QualifiedName;
use crate::core::editing::{
    commands::{
        delete_selection_command::DeleteSelectionCommand,
        editing_document::{EditingAttributeValue as CommandAttributeValue, EditingDocument},
        insert_line_break_command::InsertLineBreak,
        insert_paragraph_separator_command::InsertParagraphSeparatorCommand,
        paragraph_editing_context::{EditResult, EditingAborted},
        simple_edit_commands::{
            InsertNodeBeforeCommand, RemoveNodeCommand, SetNodeAttributeCommand,
            SimpleEditCommand,
        },
        structural_editing_context::{
            StructuralBooleanQuery, StructuralNodeFacts,
            StructuralPositionQuery,
        },
    },
    position::{Position, PositionAnchorType, PositionDOM, PositionTree},
};
use layout::values::{EditingPositionAnchorType, EditingPositionWithAffinity};
pub(super) use link_format::ApplyLinkFormat;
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
    fn Query(&self, query: Query) -> Option<ResultValue> {
        if !self.Alive() {
            return None;
        }
        self.frame.upgrade()?.CompositionText(query)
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

pub(crate) struct StructuralCommand {
    dom: Rc<CommandDOM>,
    composite: Rc<CompositeEditCommand<ImeTypingSelection>>,
}
impl StructuralCommand {
    fn Apply(&self, command: Rc<dyn SimpleEditCommand>) -> EditResult {
        self.composite.ApplyCommandToComposite(command)
    }
}
impl PositionTree for StructuralCommand {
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
impl PositionDOM for StructuralCommand {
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
impl StructuralCommand {
    pub(crate) fn GetDocument(&self) -> &Rc<EditingDocument> {
        &self.dom.editing
    }
    pub(crate) fn ApplyCommandToComposite(&self, command: Rc<dyn SimpleEditCommand>) -> EditResult {
        self.Apply(command)
    }
    pub(crate) fn CaptureStyle(&self, position: &Position<u64>, in_effect: bool) -> EditResult<NativeEditingStyle> {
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
    pub(crate) fn MergeTypingStyle(&self, mut style: NativeEditingStyle) -> EditResult<NativeEditingStyle> {
        use cssom::editing_style::EditingStyleOperation as Op;
        let frame = self.dom.frame.upgrade().ok_or(EditingAborted)?;
        let typing = self
            .dom
            .editor
            .TypingStyle()
            .map(|style| style.borrow().clone());
        if let Some(typing) = typing {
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
    pub(crate) fn PrepareStyle(
        &self,
        style: &NativeEditingStyle,
        position: &Position<u64>,
    ) -> EditResult<Option<NativeEditingStyle>> {
        let mut result = style.clone();
        result.declaration = self
            .dom
            .frame
            .upgrade()
            .ok_or(EditingAborted)?
            .EditingStyle(cssom::editing_style::EditingStyleOperation::Prepare {
                node_id: position.ComputeContainerNode(self).ok_or(EditingAborted)?,
                declaration: style.declaration.clone(),
            })
            .map_err(|_| EditingAborted)?;
        Ok((!result.declaration.SourceTextValue().empty()).then_some(result))
    }
    pub(crate) fn RemoveStyleAddedByElement(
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
    pub(crate) fn SetTypingStyle(&self, style: Option<NativeEditingStyle>) {
        self.dom
            .editor
            .SetTypingStyle(style.map(|s| Rc::new(RefCell::new(s))));
    }
    /// Paragraph moves and splits preserve the difference at the new caret.
    /// Keep both preparation and application behind the same module boundary.
    pub(crate) fn ApplyPreservedStyle(
        &self,
        style: Option<&NativeEditingStyle>,
        position: &mut Position<u64>,
    ) -> EditResult {
        if !style::editing_style::ENABLED {
            return Ok(());
        }
        if let Some(style) = style {
            if let Some(prepared) = self.PrepareStyle(style, position)? {
                *position = self.ApplyStyle(&prepared, position)?;
            }
        }
        Ok(())
    }
    fn ApplyStyle(
        &self,
        style: &NativeEditingStyle,
        position: &Position<u64>,
    ) -> EditResult<Position<u64>> {
        use cssom::editing_style::{ApplyStyleOperation, ApplyStyleResult};
        let application = self
            .dom
            .frame
            .upgrade()
            .ok_or(EditingAborted)?
            .ApplyEditingStyle(ApplyStyleOperation::Change {
                node_id: position.ComputeContainerNode(self).ok_or(EditingAborted)?,
                declaration: style.declaration.clone(),
                originals: style.original_html_equivalent_tags.clone(),
                css: self.dom.editor.ShouldStyleWithCss(),
            })
            .map_err(|_| EditingAborted)?;
        let ApplyStyleResult::Change(application) = application else {
            return Err(EditingAborted);
        };
        let mut insertion = position.clone();
        for tag in application.tags {
            let node = self.dom.CreateQualified(&tag);
            if self.dom.Read(node, |_, _, _| ()).is_none() {
                return Err(EditingAborted);
            }
            crate::core::editing::commands::composite_edit_command::InsertNodeAt(
                self, node, &insertion,
            )?;
            insertion = Position::FirstPositionInNode(node);
        }
        if !application.font_attributes.is_empty() {
            let font = self.CreateElement("font")?;
            for (name, value) in application.font_attributes {
                self.Apply(Rc::new(SetNodeAttributeCommand::new(
                    self.dom.editing.clone(),
                    font,
                    name,
                    Some(CommandAttributeValue::Text(value)),
                )))?;
            }
            crate::core::editing::commands::composite_edit_command::InsertNodeAt(
                self, font, &insertion,
            )?;
            insertion = Position::FirstPositionInNode(font);
        }
        if !application.declaration.SourceTextValue().empty() {
            let span = self.CreateElement("span")?;
            let name = QualifiedName::new(
                Default::default(),
                foundation::AtomicString::from_str("style"),
                Default::default(),
            );
            self.Apply(Rc::new(SetNodeAttributeCommand::new(
                self.dom.editing.clone(),
                span,
                name,
                Some(CommandAttributeValue::Inline(application.declaration)),
            )))?;
            crate::core::editing::commands::composite_edit_command::InsertNodeAt(
                self, span, &insertion,
            )?;
            insertion = Position::FirstPositionInNode(span);
        }
        self.SetTypingStyle(Some(style.clone()));
        Ok(insertion)
    }
    pub(crate) fn PositionBoolean(
        &self,
        position: &Position<u64>,
        other: Option<&Position<u64>>,
        query: StructuralBooleanQuery,
    ) -> bool {
        let Some(position) = CommandDOM::Native(position) else {
            return false;
        };
        matches!(
            self.dom.Query(Query::StructuralBoolean {
                position,
                other: other.and_then(CommandDOM::Native),
                query
            }),
            Some(ResultValue::StructuralBoolean(true))
        )
    }
    pub(crate) fn OriginalPlainText(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult<Vec<u16>> {
        let start = start.ToOffsetInAnchor(self);
        let end = end.ToOffsetInAnchor(self);
        match self.dom.Query(Query::Text {
            range: DOMStaticRange {
                start: DOMBoundaryPoint {
                    node_id: *start.AnchorNode().ok_or(EditingAborted)?,
                    offset: start.OffsetInAnchor(),
                },
                end: DOMBoundaryPoint {
                    node_id: *end.AnchorNode().ok_or(EditingAborted)?,
                    offset: end.OffsetInAnchor(),
                },
            },
            original: true,
        }) {
            Some(ResultValue::Text(text)) => Ok(text),
            _ => Err(EditingAborted),
        }
    }
    pub(crate) fn SetStartingSelection(&self, start: &Position<u64>, end: &Position<u64>) {
        let selection = self.composite.StartingSelection().0;
        let forward = self
            .Compare(
                &CommandDOM::Source(selection.anchor),
                &CommandDOM::Source(selection.focus),
            )
            .is_none_or(|order| order != std::cmp::Ordering::Greater);
        let (Some(start), Some(end)) = (CommandDOM::Native(start), CommandDOM::Native(end)) else {
            return;
        };
        if let Some(ResultValue::CanonicalSelection(selection)) =
            self.dom.Query(Query::CanonicalSelection(DOMSelection {
                anchor: if forward { start } else { end },
                focus: if forward { end } else { start },
                affinity: EditingTextAffinity::Downstream,
            }))
        {
            self.composite
                .SetStartingSelection(ImeTypingSelection(selection));
        }
    }
    pub(crate) fn QueryPosition(&self, p: &Position<u64>, query: StructuralPositionQuery) -> Position<u64> {
        let Some(position) = CommandDOM::Native(p) else {
            return Position::default();
        };
        match self.dom.Query(Query::StructuralPosition {
            position: EditingPositionWithAffinity {
                position,
                affinity: EditingTextAffinity::Downstream,
            },
            query,
        }) {
            Some(ResultValue::StructuralPosition(p)) => CommandDOM::Source(p.position),
            _ => Position::default(),
        }
    }
    pub(crate) fn NodeFacts(&self, node: u64) -> StructuralNodeFacts {
        match self.dom.Query(Query::StructuralNode(node)) {
            Some(ResultValue::StructuralNode(facts)) => facts,
            _ => Default::default(),
        }
    }
    pub(crate) fn EnclosingBlock(&self, p: &Position<u64>) -> Option<u64> {
        match self
            .dom
            .Query(Query::StructuralBlock(CommandDOM::Native(p)?))?
        {
            ResultValue::StructuralBlock(node) => node,
            _ => None,
        }
    }
    pub(crate) fn Track(&self, p: &Position<u64>) -> EditResult<DOMRangeHandle> {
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
    pub(crate) fn Tracked(&self, p: &DOMRangeHandle) -> Position<u64> {
        self.dom
            .document
            .borrow()
            .GetDocument()
            .Range(p)
            .map_or_else(Position::default, |range| {
                Position::new(range.start.node_id, range.start.offset)
            })
    }
    pub(crate) fn CreateDefaultParagraphElement(&self) -> EditResult<u64> {
        self.CreateElement(
            crate::core::editing::editor::DefaultParagraphElementTag(
                self.dom.editor.DefaultParagraphSeparator(),
            ),
        )
    }
    pub(crate) fn SetEndingPosition(&self, p: &Position<u64>) {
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
fn Context(
    host: &Host<'_, '_>,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
) -> StructuralCommand {
    let frame = Rc::downgrade(host.commands.selection.frame.as_ref().unwrap());
    let lifecycle = Rc::new(FrameEditingLifecycle {
        frame: frame.clone(),
        selections: host.commands.selection.selections.clone(),
        markers: host.commands.selection.editor.ime_typing.CurrentMarkerOwner(),
    });
    StructuralCommand {
        dom: Rc::new(CommandDOM {
            document: host.commands.document.clone(),
            editing: Rc::new(EditingDocument::new(
                host.commands.document.clone(),
                host.commands.emit.clone(),
                lifecycle,
            )),
            frame,
            editor: host.commands.selection.editor.ime_typing.editor.clone(),
        }),
        composite: command.clone(),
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
pub(super) fn Replace(
    host: &Host<'_, '_>,
    text: &[u16],
    selection: &ImeTypingSelection,
    select: bool,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    rebalance_all: bool,
) -> Option<ImeTypingSelection> {
    let ctx = Context(host, command);
    let range = host.Range(selection)?;
    let start = Position::new(range.start.node_id, range.start.offset);
    let end = Position::new(range.end.node_id, range.end.offset);
    let position = if start != end {
        DeleteSelectionCommand::Apply(&ctx, (start, end)).ok()?
    } else {
        start
    };
    // insert_text_command.cc:283-302: the placeholder <br> that keeps an
    // empty paragraph open (ComputePlaceholderToCollapseAt) is collapsed once
    // the paragraph receives text, insert_text_command.cc:391-403
    // (RemovePlaceholderAt after PositionInsideTextNode, re-checked through
    // LineBreakExistsAtPosition on the DOM-position lane).
    ctx.UpdateStyleAndLayout();
    let placeholder =
        crate::core::editing::editing_utilities::ComputePlaceholderToCollapseAt(&ctx, &position);
    let remove_placeholder = |ctx: &StructuralCommand| -> Option<()> {
        if !placeholder.IsNull()
            && (!foundation::RuntimeEnabledFeatures::EditingUseDomPositionApiEnabled()
                || ctx.RawLineBreakExists(&placeholder))
        {
            crate::core::editing::commands::composite_edit_command::RemovePlaceholderAt(
                ctx,
                &placeholder,
            )
            .ok()?;
        }
        Some(())
    };
    let position = position.ToOffsetInAnchor(&ctx);
    let node = position.ComputeContainerNode(&ctx)?;
    let offset = position.ComputeOffsetInContainerNode(&ctx);
    let (mut start, mut end) = if PositionTree::IsText(&ctx, &node) {
        remove_placeholder(&ctx)?;
        ctx.InsertText(node, offset, text).ok()?;
        (
            Position::new(node, offset),
            Position::new(node, offset + text.len()),
        )
    } else if !text.is_empty() {
        let text_node = ctx.dom.CreateText(text);
        crate::core::editing::commands::composite_edit_command::InsertNodeAt(
            &ctx, text_node, &position,
        )
        .ok()?;
        remove_placeholder(&ctx)?;
        (
            Position::new(text_node, 0),
            Position::new(text_node, text.len()),
        )
    } else {
        (position.clone(), position)
    };
    // insert_text_command.cc:410-425: after InsertTextIntoNode the command
    // rebalances the whitespace around the inserted text, so a space typed at
    // the end of a paragraph becomes a non-breaking space and the caret after
    // it stays a visible, distinct position (without it the next character is
    // inserted before the collapsed trailing space). Same-length replacement:
    // start and end stay valid.
    if !text.is_empty() {
        crate::core::editing::commands::composite_edit_command::RebalanceInsertedText(
            &ctx,
            &start,
            &end,
            text,
            rebalance_all,
        )
        .ok()?;
    }
    // insert_text_command.cc:428-458 applies the retained typing style to
    // the inserted range. The same ApplyStyleCommand handles style removal,
    // relative font sizes, splitting and its resulting selection.
    if style::editing_style::ENABLED && !text.is_empty() {
        let typing = ctx
            .dom
            .editor
            .TypingStyle()
            .map(|style| style.borrow().clone());
        if let Some(style) = typing {
            use crate::core::editing::commands::apply_style_command::{
                ApplyStyleRange,
            };
            ctx.SetApplyStyleSelection(&start, &end);
            ctx.UpdateStyleAndLayout();
            let prepared = ctx.PrepareStyle(&style, &end).ok()?;
            ctx.SetTypingStyle(prepared.clone());
            if let Some(style) = prepared {
                ApplyStyleRange(&ctx, &style, &start, &end).ok()?;
                let selection = command.EndingSelection();
                start = CommandDOM::Source(selection.0.anchor);
                end = CommandDOM::Source(selection.0.focus);
            }
        }
    }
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
        anchor: if select { start } else { end },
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
    let ctx = Context(host, command);
    End(
        &ctx,
        DeleteSelectionCommand::ApplyWithSmartDelete(
            &ctx,
            (
                CommandDOM::Source(selection.0.anchor),
                CommandDOM::Source(selection.0.focus),
            ),
            smart,
        )
        .ok()?,
    )
}
pub(super) fn DeleteWithExpansion(
    host: &Host<'_, '_>,
    selection: &ImeTypingSelection,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    smart: bool,
    expand: bool,
) -> Option<ImeTypingSelection> {
    let context = Context(host, command);
    let ending = DeleteSelectionCommand::ApplyWithTypingOptions(
        &context,
        (
            CommandDOM::Source(selection.0.anchor),
            CommandDOM::Source(selection.0.focus),
        ),
        smart,
        expand,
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
    let range = (
        CommandDOM::Source(selection.0.anchor),
        CommandDOM::Source(selection.0.focus),
    );
    let position = if line_break {
        InsertLineBreak(&ctx, range)
    } else {
        InsertParagraphSeparatorCommand::Apply(&ctx, range)
    };
    End(&ctx, position.ok()?)
}
pub(super) fn QuotedParagraph(
    host: &Host<'_, '_>,
    selection: &ImeTypingSelection,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
) -> Option<ImeTypingSelection> {
    let ctx = Context(host, command);
    let position=crate::core::editing::commands::break_blockquote_command::BreakBlockquoteCommand::InsertParagraphSeparatorInQuotedContent(&ctx,(CommandDOM::Source(selection.0.anchor),CommandDOM::Source(selection.0.focus))).ok()?;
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
    crate::core::editing::commands::break_blockquote_command::BreakBlockquoteCommand::SelectionStartsInTableStructure(&ctx,(CommandDOM::Source(selection.0.anchor),CommandDOM::Source(selection.0.focus)))
}

impl StructuralCommand {
    pub(crate) fn SetFrameSelectionBeforeRootRemoval(&self, position: &Position<u64>) {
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
pub(super) enum DeletionStructuralOperation {
    MailBlockquote,
    EmptyList,
    EmptyRoot,
}
pub(super) fn DeletionStructural(
    host: &Host<'_, '_>,
    command: &Rc<CompositeEditCommand<ImeTypingSelection>>,
    operation: DeletionStructuralOperation,
) -> EditResult<bool> {
    use crate::core::editing::commands::typing_deletion_structural as source;
    let context = Context(host, command);
    let ending = command.EndingSelection();
    if ending.0.anchor != ending.0.focus {
        return Ok(false);
    }
    let position = CommandDOM::Source(ending.0.anchor);
    match operation {
        DeletionStructuralOperation::MailBlockquote => source::BreakOutOfEmptyMailBlockquotedParagraph(&context,&position),
        DeletionStructuralOperation::EmptyList => Ok(crate::core::editing::commands::composite_edit_command::BreakOutOfEmptyListItem(&context,&position)?.is_some()),
        DeletionStructuralOperation::EmptyRoot => source::MakeEditableRootEmpty(&context,&position),
    }
}
