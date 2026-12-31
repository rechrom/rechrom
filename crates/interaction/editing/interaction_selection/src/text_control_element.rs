//! Blink core/html/forms/text_control_element.cc:485-496, 576-651, 871-875,
//! 901-915. One borrowed control for a synchronous selection change.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.

use crate::ISelectionFrameClient;
use interaction_editing_core::core::editing::{
    editing_owners::{self, InteractionDocument},
    local_frame_selection::PageFrameSelection,
};
use layout::values::{
    DOMSelection, EditingPosition, EditingTextAffinity, Selection, SelectionState,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextControlSelectionSnapshot {
    pub start: usize,
    pub end: usize,
    pub backward: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlSelectionSource {
    Binding,
    DefaultAction,
}

/// Only the focused control can publish to FrameSelection. A control can
/// still retain offsets when focus and editing engines are absent.
pub struct TextControlElement<'a> {
    pub document: &'a InteractionDocument,
    pub id: u64,
    pub selections: &'a SelectionState,
    pub focused_selection: Option<&'a PageFrameSelection>,
    pub client: &'a dyn ISelectionFrameClient,
}

impl TextControlElement<'_> {
    /// HTMLInputElement::ResetImpl and SetNonDirtyValue
    /// (html_input_element.cc:1137-1147,1473-1476). The resulting inner
    /// editor length is in UTF-16 units. Update only the cached offsets,
    /// without transferring focus or scheduling a binding select event.
    pub fn DidResetControlValue(
        document: &InteractionDocument,
        id: u64,
        selections: &SelectionState,
    ) {
        editing_owners::ReadNode(document, id, |d, _, index| {
            let end = d.TextControlInnerEditorLength(index);
            selections.SetCachedControlSelection(
                d,
                id,
                Selection {
                    anchor: end,
                    focus: end,
                },
            );
        });
    }

    pub fn Snapshot(
        document: &InteractionDocument,
        id: u64,
    ) -> Option<TextControlSelectionSnapshot> {
        if !editing_owners::IsTextControl(document, id) {
            return None;
        }
        let selection = document
            .borrow()
            .GetDocument()
            .TextControlCachedSelection(id)
            .unwrap_or_default();
        Some(TextControlSelectionSnapshot {
            start: selection.Start(),
            end: selection.End(),
            backward: selection.IsBackward(),
        })
    }

    pub(super) fn UpdateSelectionOnFocus(&self, reset: bool) {
        let range = if reset && !editing_owners::IsTextAreaElement(self.document, self.id) {
            TextControlSelectionSnapshot {
                start: 0,
                end: usize::MAX,
                backward: false,
            }
        } else {
            let Some(cached) = Self::Snapshot(self.document, self.id) else {
                return;
            };
            cached
        };
        // Both select() and RestoreCachedSelection schedule select when
        // clamping or resetting changed the cached offsets.
        self.SetSelectionRange(range, ControlSelectionSource::Binding);
    }

    pub fn SetSelectionRange(
        &self,
        range: TextControlSelectionSnapshot,
        source: ControlSelectionSource,
    ) -> bool {
        let (offsets, changed, endpoints, cached_target) = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let Some(index) = document.FindNodeById(self.id) else {
                return false;
            };
            if !document.LiveNodeAt(index).IsTextControl() {
                return false;
            }
            let end = range.end.min(document.TextControlInnerEditorLength(index));
            let start = range.start.min(end);
            let offsets = if range.backward {
                Selection {
                    anchor: end,
                    focus: start,
                }
            } else {
                Selection {
                    anchor: start,
                    focus: end,
                }
            };
            let changed = self.selections.Get(document, self.id).unwrap_or_default() != offsets;
            let endpoints = self
                .focused_selection
                .filter(|_| {
                    !document.ShouldUpdateSelectionAfterLayout()
                        && document.IsConnectedToDocument(index)
                })
                .and_then(|frame| {
                    let position = |offset| {
                        let point = document.TextControlInnerEditorPosition(index, offset)?;
                        Some(EditingPosition::new(point.node_id, point.offset))
                    };
                    let anchor = position(offsets.anchor)?;
                    let focus = if start == end {
                        anchor
                    } else {
                        position(offsets.focus)?
                    };
                    Some((
                        frame,
                        DOMSelection {
                            anchor,
                            focus,
                            affinity: EditingTextAffinity::Downstream,
                        },
                    ))
                });
            let mut cached_target = None;
            if endpoints.is_none() {
                self.selections
                    .SetCachedControlSelection(document, self.id, offsets);
                if changed && foundation::RuntimeEnabledFeatures::DispatchSelectionchangeEventPerElementEnabled() {
                    cached_target = Some(if document.IsInShadowTree(index) {
                        document.Node(document.Root()).Id()
                    } else {
                        self.id
                    });
                }
            }
            (offsets, changed, endpoints, cached_target)
        };

        if let Some((frame, endpoints)) = endpoints {
            frame.SetTextControlSelection(self.id, offsets, endpoints, range.backward);
        } else if let Some(target) = cached_target {
            self.client.ScheduleSelectionchange(target);
        }
        if changed && source == ControlSelectionSource::Binding {
            self.document
                .borrow()
                .GetDocument()
                .EnqueueAnimationFrameEventRecord(dom::persistent_document::AnimationFrameEvent {
                    node_id: self.id,
                    event_type: "select",
                    detail: dom::persistent_document::AnimationFrameEventDetail::BubblingEvent,
                });
        }
        true
    }
}
