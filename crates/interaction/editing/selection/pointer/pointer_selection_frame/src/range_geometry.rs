// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-1524.
//! SelectionController word and user-select geometry. Layout loans end
//! before selectstart, focus updates or a write to the frame selection.
use super::{EventTargetRef, FrameMouseSelection, FrameSelectionPositions, P, S};
use layout::values::{DOMSelection, EditingPositionWithAffinity};
use std::rc::Rc;

impl FrameMouseSelection<'_> {
    pub fn PositionIsValid(&self, p: &P) -> bool {
        Rc::ptr_eq(
            p.frame.DocumentOwner(),
            self.positions.frame.DocumentOwner(),
        ) && self
            .positions
            .QueryFlat(|ctx| ctx.IsValidDOMPosition(p.value))
            .unwrap_or(false)
    }

    // selection_controller.cc:372-413. Measure UTF-16 units without copying
    // the selected text, including object replacement characters in editors.
    pub fn TextDistancesToEndpoints(
        &self,
        start: &P,
        position: &P,
        end: &P,
    ) -> Option<(usize, usize)> {
        self.positions.QueryFlat(|ctx| {
            let distance = |a: &P, b: &P| {
                let selection = DOMSelection {
                    anchor: a.value.position,
                    focus: b.value.position,
                    affinity: a.value.affinity,
                };
                ctx.RangeLength(selection)
            };
            (distance(start, position), distance(position, end))
        })
    }

    // selection_controller.cc:749-826. A leading LF disqualifies the whole
    // candidate. Otherwise it needs at least one non-whitespace character.
    pub fn HasSelectableWord(&self, s: &S) -> bool {
        let Some(selection) = s.value else {
            return false;
        };
        self.positions
            .QueryFlat(|ctx| ctx.HasSelectableWord(selection))
            .unwrap_or(false)
    }
}
impl FrameSelectionPositions<'_> {
    pub(super) fn VisiblePosition(&self, value: EditingPositionWithAffinity) -> Option<P> {
        let visible = self.QueryFlat(|ctx| ctx.VisibleCaret(value))??;
        self.Position(visible)
    }
    pub fn FirstPositionInOrBefore(&self, n: &EventTargetRef) -> Option<P> {
        let node = self.NodeId(n)?;
        let caret = self.QueryFlat(|ctx| ctx.FirstVisibleInOrBefore(node))??;
        self.Position(caret)
    }

    pub fn RootUserSelectAllBounds(&self, n: &EventTargetRef) -> Option<(P, P)> {
        let id = self.NodeId(n)?;
        let (start, end) = self.QueryFlat(|ctx| ctx.RootUserSelectAllBounds(id))??;
        Some((self.Position(start)?, self.Position(end)?))
    }

    pub fn IsLastPositionInEditableRoot(&self, p: &P, s: &S) -> bool {
        let Some(selection) = s.value else {
            return false;
        };
        self.QueryFlat(|ctx| ctx.IsLastPositionInEditableRoot(p.value.position, selection))
            .unwrap_or(false)
    }

    pub fn SkipWhitespace(&self, p: &P) -> P {
        self.QueryFlat(|ctx| ctx.SkipWhitespace(p.value))
            .flatten()
            .and_then(|value| self.Position(value))
            .unwrap_or_else(|| p.clone())
    }

    pub fn IsSelectionValidAfterEvent(&self, s: &S) -> bool {
        let Some(selection) = s.value else {
            return true;
        };
        // Both endpoints must still belong to this document after selectstart.
        Rc::ptr_eq(self.frame.DocumentOwner(), s.frame.DocumentOwner())
            && self
                .QueryFlat(|ctx| {
                    [selection.anchor, selection.focus]
                        .into_iter()
                        .all(|position| {
                            ctx.IsValidDOMPosition(EditingPositionWithAffinity {
                                position,
                                affinity: selection.affinity,
                            })
                        })
                })
                .unwrap_or(false)
    }
    pub fn VisibleSelection(&self, s: &S) -> S {
        let result = s
            .value
            .and_then(|selection| self.QueryFlat(|ctx| ctx.VisibleFlatSelection(selection))?);
        self.Selection(result)
    }
}
