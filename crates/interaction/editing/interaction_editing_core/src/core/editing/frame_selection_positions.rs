// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/selection_controller.cc:72-136.
//! Positions saved by the controller retain their document across input turns.
//! Both selection containment and pointer input read the same frame geometry.
use crate::core::editing::local_frame_selection::PageFrameSelection;
use interaction_hit_testing::prepared::PointerGeometryError;
pub use interaction_hit_testing::prepared::PointerHitResult;
use layout::values::{EditingPosition, EditingPositionWithAffinity, EditingTextAffinity};
use std::{cmp::Ordering, rc::Rc};
use text_break::word_break_iterator::TextBreakLocale;

/// Each selection is bound to one Document for life. Retain that selection
/// for a saved anchor and compare Documents, even after a frame navigates.
#[derive(Clone)]
pub struct FrameSelectionPosition {
    pub value: EditingPositionWithAffinity,
    pub frame: Rc<PageFrameSelection>,
    pub locale: TextBreakLocale,
}

impl PartialEq for FrameSelectionPosition {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(self.frame.DocumentOwner(), other.frame.DocumentOwner())
            && self.value.position == other.value.position
    }
}
impl PartialOrd for FrameSelectionPosition {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        if !Rc::ptr_eq(self.frame.DocumentOwner(), other.frame.DocumentOwner()) {
            return None;
        }
        Self::Compare(
            &self.frame,
            &self.locale,
            self.value.position,
            other.value.position,
        )
    }
}
impl FrameSelectionPosition {
    /// Both endpoints come from one flat selection in this frame.
    pub fn Compare(
        frame: &PageFrameSelection,
        locale: &TextBreakLocale,
        a: EditingPosition,
        b: EditingPosition,
    ) -> Option<Ordering> {
        frame.WithFlatPositions(locale, |ctx| {
            let flat = |position| {
                ctx.SourceCaretPosition(EditingPositionWithAffinity {
                    position,
                    affinity: EditingTextAffinity::Downstream,
                })
                .position
            };
            ctx.ComparePositions(&flat(a), &flat(b))
        })?
    }
}

#[derive(Clone, Debug)]
pub enum SelectionPositionsError {
    MissingTextSettings,
    UnavailableGeometry,
    HitTest(PointerGeometryError),
}
