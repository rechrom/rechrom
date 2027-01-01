//! DOM selection geometry over Blink's visible positions and text iterator.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// core/editing/commands/editor_command.cc:325-342,382-396,911-1037.
// The command owns the range policy and dispatch. This adapter only lends
// positions while the layout and text settings are both current.
use super::{EditingPositionContext, NativeDOMSelection, NativePosition, SourcePosition};
use crate::core::editing::{
    editing_behavior::InteractionTextSettings,
    position::{PositionWithAffinity, TextAffinity},
    text_granularity::TextGranularity,
    visible_navigation,
    visible_position::VisiblePosition,
    visible_selection,
    visible_units::EditingBoundaryCrossingRule as Rule,
    visible_units_commands,
};
use dom::{DOMStaticRange, Document};
use interaction_query::commands::{ISelectionCommandQuery, IVisibleCaretQuery};
use layout::{
    result::LayoutOutput,
    values::{DOMSelection, EditingPosition, EditingPositionWithAffinity, EditingTextAffinity},
};

pub fn WithSelectionCommandQuery(
    document: &Document,
    layout: LayoutOutput<'_>,
    settings: &InteractionTextSettings,
    read: &mut dyn FnMut(&dyn ISelectionCommandQuery),
) {
    let _lifecycle = document.Lifecycle().DisallowTransition();
    read(&EditingPositionContext::ForLayout(document, layout).ForSelection(settings));
}

impl ISelectionCommandQuery for EditingPositionContext<'_> {
    fn NormalizedRange(
        &self,
        selection: DOMSelection,
        expand: Option<TextGranularity>,
    ) -> Option<DOMSelection> {
        let mut visible = self.VisibleDOMSelection(selection);
        if let Some(granularity) = expand {
            visible = visible_selection::ExpandWithGranularity(self, &visible, granularity);
        }
        let (a, f) =
            visible_selection::NormalizeSelectionRange(self, &visible.anchor, &visible.focus)?;
        NativeDOMSelection(&a, &f, TextAffinity::Downstream)
    }

    fn WithVisibleCaret(
        &self,
        selection: DOMSelection,
        read: &mut dyn FnMut(&mut dyn IVisibleCaretQuery),
    ) {
        let selection = self.VisibleDOMSelection(selection);
        if selection.anchor.IsNull() || selection.anchor != selection.focus {
            return;
        }
        let current = VisiblePosition::Create(
            self,
            PositionWithAffinity {
                position: selection.anchor,
                affinity: selection.affinity,
            },
        );
        if !current.IsNull() {
            read(&mut VisibleCaret {
                context: self,
                current,
            });
        }
    }

    fn CopyRenderedText(&self, range: DOMStaticRange, output: &mut [u16]) -> Option<usize> {
        use interaction_query::ITextRangeQuery;
        let mut count = 0;
        let mut complete = true;
        self.VisitRenderedText(range, &mut |run| {
            if run.len() > output.len() - count {
                complete = false;
                return false;
            }
            output[count..count + run.len()].copy_from_slice(run);
            count += run.len();
            true
        });
        complete.then_some(count)
    }
}

struct VisibleCaret<'a> {
    context: &'a EditingPositionContext<'a>,
    current: VisiblePosition<u64>,
}

impl IVisibleCaretQuery for VisibleCaret<'_> {
    fn Position(&self) -> Option<EditingPosition> {
        Some(NativePosition(self.current.DeepEquivalent(), TextAffinity::Downstream)?.position)
    }

    fn IsEndOfParagraph(&self) -> bool {
        visible_units_commands::IsEndOfParagraph(self.context, &self.current)
    }

    fn ParagraphStart(&self) -> Option<EditingPosition> {
        let start = visible_units_commands::StartOfParagraph(self.context, &self.current);
        Some(NativePosition(start.DeepEquivalent(), TextAffinity::Downstream)?.position)
    }

    fn Next(&mut self) {
        self.current = visible_navigation::NextPositionOf(
            self.context,
            self.current.ToPositionWithAffinity(),
            Rule::CannotCross,
        );
    }

    fn Previous(&mut self) {
        self.current = visible_navigation::PreviousPositionOf(
            self.context,
            self.current.DeepEquivalent(),
            Rule::CannotCross,
        );
    }

    fn RangeTo(&self, end: EditingPosition) -> Option<DOMStaticRange> {
        let end = SourcePosition(EditingPositionWithAffinity {
            position: end,
            affinity: EditingTextAffinity::Downstream,
        });
        self.context
            .StaticRange(self.current.DeepEquivalent(), &end.position)
    }
}
