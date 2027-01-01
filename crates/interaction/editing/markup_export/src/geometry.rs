//! serialization.cc:228-327 and styled_markup_serializer.cc:173-261.
//! Borrow Position, VisiblePosition and text traversal from the frame.
use crate::{
    markup_accumulator::MarkupDocument,
    markup_range,
    styled_markup_accumulator::TextOffset,
    styled_markup_serializer::{
        self as styled, MarkupRange, MarkupTree, SerializationNodeFacts, StyledMarkupDocument,
    },
    CreateMarkupOptions, MarkupRangeContext, MarkupRangeResult, MarkupRangeSource,
    SerializationError,
};
use cssom::editing_style::SerializationStyleOperation as StyleOp;
use dom::{DOMNamespace, DOMNodeType};
use interaction_editing_core::core::editing::{
    editing_position_context::EditingPositionContext,
    iterators::{text_iterator, text_iterator_behavior::TextIteratorBehavior},
    position::Position,
    serializers::{selection_markup::MarkupStyleQueries, serialization},
};
use layout::values::{DOMSelection, EditingPositionWithAffinity};
struct NativeStyledMarkup<'a> {
    context: EditingPositionContext<'a>,
    styles: &'a dyn MarkupStyleQueries,
}
impl NativeStyledMarkup<'_> {
    fn Style(&self, op: StyleOp) -> Result<cssom::CSSInlineStyle, SerializationError> {
        self.styles.Query(op).map_err(|error| match error {
            cssom::editing_style::EditingStyleError::UnsupportedResource => {
                SerializationError::UnsupportedResource
            }
            _ => SerializationError::MissingStyle,
        })
    }
    fn Id(&self, n: usize) -> u64 {
        self.context.Document().Node(n).Id()
    }
}
impl StyledMarkupDocument for NativeStyledMarkup<'_> {
    fn GetDocument(&self) -> &dom::Document {
        self.context.Document()
    }
    type Style = cssom::CSSInlineStyle;
    fn Facts(&self, n: usize) -> SerializationNodeFacts {
        let node = self.context.Document().Node(n);
        let layout = self
            .context
            .LayoutView()
            .and_then(|layout| layout.Node(node.Id()));
        let facts = layout.as_ref().map(|l| l.EditingParagraphLayoutFacts());
        let style = self.context.Document().ResolvedStyleFor(n);
        SerializationNodeFacts {
            has_layout_object: layout.is_some(),
            is_html_element: node.Type() == DOMNodeType::kElement
                && node.Namespace() == DOMNamespace::kHTML,
            enclosing_block: facts.as_ref().is_some_and(|f| f.is_enclosing_block),
            can_have_children_for_editing: node.Type() != DOMNodeType::kText
                && self.context.Document().CanContainRangeEndPoint(n),
            selectable: facts.as_ref().is_none_or(|f| f.selectable),
            display_contents: style.is_some_and(|s| s.own_display_contents),
            preserve_breaks: style
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| s.ShouldPreserveBreaks()),
            user_agent_shadow_host: self.context.Document().ShadowRoot(n).is_some_and(|r| {
                self.context.Document().ShadowRootMode(r)
                    == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
            }),
        }
    }
    fn RenderedText(
        &self,
        n: usize,
        start: usize,
        end: usize,
        ignore: bool,
    ) -> Result<Vec<u16>, SerializationError> {
        let context = self.context;
        let mut behavior = TextIteratorBehavior::default();
        behavior.SetIgnoresCssTextTransforms(ignore);
        Ok(text_iterator::PlainText(
            &context,
            &Position::new(self.Id(n), start),
            &Position::new(self.Id(n), end),
            behavior,
        ))
    }
    fn WrappingStyle(
        &self,
        n: usize,
        annotate: bool,
    ) -> Result<Option<Self::Style>, SerializationError> {
        if !style::editing_style::ENABLED {
            return Ok(None);
        }
        self.Style(StyleOp::Wrapping {
            node_id: self.Id(n),
            annotate,
        })
        .map(Some)
    }
    fn InlineStyle(
        &self,
        n: usize,
        wrapping: Option<&Self::Style>,
        annotate: bool,
        sanitize: bool,
        force_inline: bool,
        remove_float: bool,
    ) -> Result<Self::Style, SerializationError> {
        self.Style(StyleOp::Inline {
            node_id: self.Id(n),
            wrapping: wrapping.cloned(),
            annotate,
            sanitize,
            force_inline,
            remove_float,
        })
    }
    fn TextWrappingStyle(
        &self,
        wrapping: &Self::Style,
        sanitize: bool,
    ) -> Result<Self::Style, SerializationError> {
        self.Style(StyleOp::Text {
            wrapping: wrapping.clone(),
            sanitize,
        })
    }
    fn FullySelectedRootStyle(&self, n: usize) -> Result<Self::Style, SerializationError> {
        self.Style(StyleOp::FullySelectedRoot {
            node_id: self.Id(n),
        })
    }
    fn StyleText<'a>(&self, style: &'a Self::Style) -> &'a [u16] {
        style.SourceTextUTF16()
    }
}
pub(super) fn SourceSelection(
    context: &EditingPositionContext<'_>,
    selection: DOMSelection,
) -> (Position<u64>, Position<u64>) {
    (
        context
            .SourceCaretPosition(EditingPositionWithAffinity {
                position: selection.anchor,
                affinity: selection.affinity,
            })
            .position,
        context
            .SourceCaretPosition(EditingPositionWithAffinity {
                position: selection.focus,
                affinity: selection.affinity,
            })
            .position,
    )
}
fn PrepareRange(
    context: &EditingPositionContext<'_>,
    start: Position<u64>,
    end: Position<u64>,
    annotate: bool,
    constraining_ancestor: Option<u64>,
) -> Option<MarkupRange<usize>> {
    let range = markup_range::PrepareRange(context, start, end, annotate, constraining_ancestor)?;
    let offset = |offset: TextOffset<u64>| {
        Some(TextOffset {
            node: context.Document().FindNodeById(offset.node)?,
            offset: offset.offset,
        })
    };
    Some(MarkupRange {
        first_node: range
            .first_node
            .and_then(|n| context.Document().FindNodeById(n)),
        past_end: range
            .past_end
            .and_then(|n| context.Document().FindNodeById(n)),
        start: range.start.and_then(offset),
        end: range.end.and_then(offset),
        highest_node_to_serialize: range
            .highest_node_to_serialize
            .and_then(|n| context.Document().FindNodeById(n)),
        fully_selected_root: range
            .fully_selected_root
            .and_then(|n| context.Document().FindNodeById(n)),
        interchange_newline_at_start: range.interchange_newline_at_start,
        interchange_newline_at_end: range.interchange_newline_at_end,
        first_node_after_start_newline: range
            .first_node_after_start_newline
            .and_then(|n| context.Document().FindNodeById(n)),
        only_interchange_newline: range.only_interchange_newline,
    })
}

pub(super) fn Serialize(ctx: &MarkupRangeContext<'_>) -> MarkupRangeResult {
    let _lifecycle = ctx.document.Lifecycle().DisallowTransition();
    let context = EditingPositionContext::ForLayout(ctx.document, ctx.layout);
    match ctx.source {
        MarkupRangeSource::Selection {
            selection,
            constraining_ancestor,
        } => {
            let flat = context.Flat();
            let (anchor, focus) = SourceSelection(&context, selection);
            let Some((start, end)) =
                serialization::ComputeRangeForSerialization(&context, &flat, &anchor, &focus)
            else {
                return Ok(Vec::new());
            };
            SerializePrepared(
                &flat,
                ctx.styles,
                start,
                end,
                MarkupTree::Flat,
                ctx.options,
                constraining_ancestor,
            )
        }
        MarkupRangeSource::StagingBody { body } => {
            let node = ctx.document.Node(body).Id();
            SerializePrepared(
                &context,
                ctx.styles,
                Position::FirstPositionInNode(node),
                Position::LastPositionInNode(&context, &node),
                MarkupTree::DOM,
                ctx.options,
                None,
            )
        }
    }
}
fn SerializePrepared(
    context: &EditingPositionContext<'_>,
    styles: &dyn MarkupStyleQueries,
    start: Position<u64>,
    end: Position<u64>,
    tree: MarkupTree,
    mut options: CreateMarkupOptions,
    constraining_ancestor: Option<u64>,
) -> Result<Vec<u16>, SerializationError> {
    options.serialization = MarkupDocument(context.Document()).SerializationType();
    if constraining_ancestor.is_some_and(|node| context.Document().FindNodeById(node).is_none()) {
        return Err(SerializationError::InvalidRange);
    }
    let range = PrepareRange(
        context,
        start,
        end,
        options.annotate_for_interchange,
        constraining_ancestor,
    )
    .ok_or(SerializationError::InvalidRange)?;
    let native = NativeStyledMarkup {
        context: *context,
        styles,
    };
    styled::CreateMarkup(&native, range, tree, options)
}
