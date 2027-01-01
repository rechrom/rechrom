//! Live paragraph operations inside one frame-owned composite edit.
use super::*;
use crate::core::editing::commands::{
    paragraph_editing_context::ParagraphEdit, simple_edit_commands::MergeIdenticalElementsCommand,
};

pub struct MovingParagraphHost<'a, 'host, 'scope> {
    host: &'a Host<'host, 'scope>,
    context: &'a StructuralCommand<'a>,
}
impl MovingParagraphHost<'_, '_, '_> {
    pub fn Context(&self) -> &StructuralCommand<'_> {
        self.context
    }
    pub fn MoveParagraphs(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
        destination: &Position<u64>,
        preserve_style: bool,
        constraining_ancestor: Option<u64>,
    ) -> EditResult {
        use crate::core::editing::commands::paragraph_move::ParagraphTransferContext;
        let engine = self.context.paragraph_move.ok_or(EditingAborted)?;
        engine.MoveWithFragment(ParagraphTransferContext {
            host: self,
            start,
            end,
            destination,
            preserve_style,
            constraining_ancestor,
        })
    }

    pub fn CreateFragment(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
        constraining_ancestor: Option<u64>,
    ) -> EditResult<u64> {
        let selection = DOMSelection {
            anchor: CommandDOM::Native(start).ok_or(EditingAborted)?,
            focus: CommandDOM::Native(end).ok_or(EditingAborted)?,
            affinity: EditingTextAffinity::Downstream,
        };
        let exporter = self.host.commands.dispatcher.MarkupExportEngine().ok_or(EditingAborted)?;
        let markup = self
            .host
            .Frame()
            .SerializeParagraphForMove(exporter, selection, constraining_ancestor)
            .map_err(|_| EditingAborted)?;
        use crate::core::editing::serializers::markup_import::MarkupSource;
        let sanitizer = self.host.Frame().MarkupSanitizationHost();
        // A nonempty move must materialize its fragment before deleting the source.
        let fragment = self.host.commands.dispatcher.ImportMarkup(
            &self.context.dom.document,
            &markup,
            MarkupSource::Sanitized {
                host: sanitizer.as_ref(),
                offsets: 0..markup.len(),
                base_url: "",
            },
        ).map_err(|_| EditingAborted)?.ok_or(EditingAborted)?;
        Ok(fragment.root.Id())
    }
    pub fn InsertMovedFragment(
        &self,
        fragment: Option<u64>,
        root: u64,
        destination: &Position<u64>,
        preserve_style: bool,
    ) -> EditResult {
        use crate::core::editing::commands::{
            replace_selection_command::ReplaceSelectionOptions,
            selection_replacement::FragmentInsertionContext,
        };
        let target = FragmentInsertionContext {
            command: self.context,
            start: destination,
            end: destination,
            options: ReplaceSelectionOptions {
                select_replacement: true,
                moving_paragraph: true,
                match_style: !preserve_style,
                ..Default::default()
            },
            input_type: InputType::kNone,
        };
        replacement::Replace(self.host, fragment, root, &target)?;
        Ok(())
    }
    pub fn RangeLength(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> EditResult<usize> {
        use crate::core::editing::iterators::{
            text_iterator, text_iterator_behavior::TextIteratorBehavior,
        };
        if start.IsNull() || end.IsNull() {
            return Err(EditingAborted);
        }
        self.context.dom.WithPositions(|ctx| {
            text_iterator::RangeLength(
                ctx, start, end,
                TextIteratorBehavior::AllVisiblePositionsIncludingShadowRootRangeLengthBehavior(),
            )
        }).ok_or(EditingAborted)
    }
    pub fn PositionForIndex(&self, index: usize) -> Position<u64> {
        self.context.dom.WithPositions(|ctx| ctx.MovingParagraphPositionForIndex(index))
            .flatten().unwrap_or_default()
    }
    pub fn DocumentElement(&self) -> Option<u64> {
        let owner = self.context.dom.document.borrow();
        let document = owner.GetDocument();
        Some(document.Node(document.DocumentElement()?).Id())
    }
}
impl StructuralCommand<'_> {
    pub fn CloneNode(&self, node: u64, deep: bool) -> EditResult<u64> {
        let document = &self.dom.editing;
        let clone = document.CloneNode(node, deep).ok_or(EditingAborted)?;
        document
            .Exists(clone)
            .then_some(clone)
            .ok_or(EditingAborted)
    }
    pub fn SetEndingRange(&self, start: &Position<u64>, end: &Position<u64>) {
        self.SetEndingReplacementSelection(start, end);
    }
}
impl StructuralCommand<'_> {
    pub fn IsInlineElement(&self, node: u64) -> bool {
        self.dom
            .Read(node, |document, n, index| {
                n.Type() == DOMNodeType::kElement
                    && document
                        .ResolvedStyleFor(index)
                        .and_then(|s| s.ComputedStyle())
                        .is_some_and(|s| {
                            matches!(
                                s.Display(),
                                style_values::EDisplay::kInline | style_values::EDisplay::kRuby
                            )
                        })
            })
            .unwrap_or(false)
    }
    pub fn EndingRange(&self) -> (Position<u64>, Position<u64>) {
        let (first, second) = self.EndingPositions();
        if self.Compare(&first, &second) == Some(std::cmp::Ordering::Greater) {
            (second, first)
        } else {
            (first, second)
        }
    }
    pub fn EndingDomRange(&self) -> (Position<u64>, Position<u64>) {
        let selection = self.composite.EndingDomSelection().0;
        let first = CommandDOM::Source(selection.anchor);
        let second = CommandDOM::Source(selection.focus);
        if self.Compare(&first, &second) == Some(std::cmp::Ordering::Greater) {
            (second, first)
        } else {
            (first, second)
        }
    }
    pub fn EditingUseDomPositionApiEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::EditingUseDomPositionApiEnabled()
    }
    // List editing can lose one endpoint while the other remains connected.
    // Keep both results independent but measure them in the same layout.
    pub fn VisiblePositionIndices(
        &self,
        start: &Position<u64>,
        end: &Position<u64>,
    ) -> [Option<(u64, usize)>; 2] {
        self.dom
            .WithPositions(|ctx| {
                [start, end].map(|position| {
                    position.AnchorNode()?;
                    ctx.IndexForVisiblePosition(position)
                })
            })
            .unwrap_or_default()
    }
    pub fn VisiblePositionForIndex(&self, scope: u64, index: usize) -> Position<u64> {
        self.dom
            .WithPositions(|ctx| ctx.VisiblePositionForIndex(scope, index))
            .flatten()
            .unwrap_or_default()
    }
    pub fn VisibleRangeForIndices(
        &self,
        scope: u64,
        start: usize,
        end: usize,
    ) -> Option<(Position<u64>, Position<u64>)> {
        self.dom.WithPositions(|ctx| {
            let start = ctx.VisiblePositionForIndex(scope, start)?;
            let end = ctx.VisiblePositionForIndex(scope, end)?;
            (!start.IsNull() && !end.IsNull()).then_some((start, end))
        })?
    }
    pub fn MergeIdenticalElements(&self, first: u64, second: u64) -> EditResult {
        if self.NextSibling(&first) != Some(second) {
            self.Remove(second)?;
            if let Some(next) = self.NextSibling(&first) {
                self.InsertBefore(second, next)?;
            } else {
                self.Append(second, self.Parent(&first).ok_or(EditingAborted)?)?;
            }
        }
        self.Apply(Rc::new(MergeIdenticalElementsCommand::new(
            self.dom.editing.clone(),
            first,
            second,
        )))
    }
    pub fn CopyInlineStyle(&self, from: u64, to: u64) -> EditResult {
        let style = self
            .dom
            .Read(from, |_, node, _| {
                node.AttributeValueUTF16Slice("style").map(Rc::from)
            })
            .flatten();
        if let Some(style) = style {
            self.SetApplyAttribute(
                to,
                &QualifiedName::new(
                    Default::default(),
                    foundation::AtomicString::from_str("style"),
                    Default::default(),
                ),
                Some(style),
            )?;
        }
        Ok(())
    }
    pub fn CreateCommandText(&self, text: &[u16]) -> EditResult<u64> {
        let node = self.dom.CreateText(text);
        self.dom.Read(node, |_, _, _| node).ok_or(EditingAborted)
    }
    pub fn SetInlineStyleText(&self, node: u64, style: &str) -> EditResult {
        self.SetApplyAttribute(
            node,
            &QualifiedName::new(
                Default::default(),
                foundation::AtomicString::from_str("style"),
                Default::default(),
            ),
            Some(style.encode_utf16().collect::<Vec<_>>().into()),
        )
    }
    pub fn EnsureNodeVisibility(&self, node: u64) -> EditResult<bool> {
        // editing_utilities.cc:201-214. This port is called for the new,
        // attribute-free BR placeholder and preserves CSS !important.
        let (hidden, none) = self
            .dom
            .Read(node, |document, _, index| {
                document
                    .ResolvedStyleFor(index)
                    .and_then(|s| s.ComputedStyle())
                    .map(|s| {
                        (
                            s.Visibility() == style_values::style_constants::EVisibility::kHidden,
                            s.Display() == style_values::style_constants::EDisplay::kNone,
                        )
                    })
            })
            .flatten()
            .ok_or(EditingAborted)?;
        let style = match (hidden, none) {
            (false, false) => return Ok(false),
            (true, false) => "visibility: visible !important;",
            (false, true) => "display: inline !important;",
            (true, true) => "visibility: visible !important;display: inline !important;",
        };
        self.SetInlineStyleText(node, style)?;
        Ok(true)
    }
}

pub(in super::super) fn ApplyParagraphEdit(
    host: &Host<'_, '_>,
    edit: &dyn ParagraphEdit,
    composite: &Rc<CompositeEditCommand<ImeTypingSelection>>,
) -> EditResult {
    let c = Context(host, composite);
    let moving = MovingParagraphHost { host, context: &c };
    c.UpdateStyleAndLayout();
    let range = host
        .Range(&composite.EndingSelection())
        .ok_or(EditingAborted)?;
    let start = Position::new(range.start.node_id, range.start.offset);
    let end = Position::new(range.end.node_id, range.end.offset);
    edit.Apply(&moving, start, end)
}
