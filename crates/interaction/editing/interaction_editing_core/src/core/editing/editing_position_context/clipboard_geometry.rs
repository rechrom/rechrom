//! FrameSelection reads shared by clipboard commands, drag and DOM Selection.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! clipboard_commands.cc:177-219, drag_controller.cc:1326-1336.
use super::*;
use crate::core::editing::{
    iterators::{text_iterator, text_iterator_behavior::TextIteratorBehavior},
    serializers::serialization::ComputeRangeForSerialization,
};

impl EditingPositionContext<'_> {
    pub(crate) fn SelectedTextForClipboard(
        &self,
        selection: DOMSelection,
        include_image_alt_text: bool,
    ) -> Vec<u16> {
        let anchor = SourcePosition(EditingPositionWithAffinity {
            position: selection.anchor,
            affinity: selection.affinity,
        });
        let focus = SourcePosition(EditingPositionWithAffinity {
            position: selection.focus,
            affinity: selection.affinity,
        });
        let flat = self.Flat();
        let Some((start, end)) =
            ComputeRangeForSerialization(self, &flat, &anchor.position, &focus.position)
        else {
            return Vec::new();
        };
        let mut behavior = TextIteratorBehavior::default();
        behavior
            .SetEmitsImageAltText(include_image_alt_text)
            .SetSkipsUnselectableContent(true)
            .SetEntersTextControls(true)
            .SetIgnoresCssTextTransforms(true);
        let mut text = text_iterator::PlainText(&flat, &start, &end, behavior);
        text.retain(|unit| *unit != 0);
        text
    }

    /// clipboard_commands.cc:177-219. Resolve the ordered visible start
    /// once. Only the node id crosses the layout borrow.
    pub(crate) fn FindEventTargetForClipboardEvent(
        &self,
        selection: Option<DOMSelection>,
        focused: Option<u64>,
        has_focus: bool,
    ) -> Option<u64> {
        let visible = self.VisibleDOMEndpoints(selection);
        let start = visible.map(|s| DOMSelectionStart(self, s));
        let body = || {
            self.document
                .BodyElement()
                .map(|i| self.document.Node(i).Id())
        };
        if self.SelectionIsHidden(visible, start.as_ref(), has_focus) {
            return focused
                .filter(|node| !self.IsEditableNodeValue(node))
                .or_else(body);
        }
        let mut node = start
            .and_then(|s| s.ComputeContainerNode(self))
            .and_then(|id| self.Index(&id));
        while let Some(index) = node {
            let current = self.document.Node(index);
            if current.Type() == DOMNodeType::kElement {
                if let Some(root) = self.document.ContainingShadowRoot(index) {
                    if self.document.ShadowRootMode(root)
                        == Some(dom::persistent_document::DOMShadowRootMode::kUserAgent)
                    {
                        let host = self.document.OwnerShadowHost(index)?;
                        return Some(self.document.Node(host).Id());
                    }
                }
                return Some(current.Id());
            }
            node = current.Parent();
        }
        body()
    }
}
