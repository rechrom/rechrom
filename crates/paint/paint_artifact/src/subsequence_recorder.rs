//! Scoped subsequence cache boundary.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/platform/graphics/paint/subsequence_recorder.h`.

use std::{cell::RefCell, sync::Arc};

use crate::DisplayItemClientInfo;
use crate::PaintResult;

use crate::graphics_context::GraphicsContextOwner;

/// Source: `subsequence_recorder.h:28-53`.
pub struct SubsequenceRecorder<'c, C: GraphicsContextOwner> {
    context_: &'c RefCell<C>,
    subsequence_index_: usize,
}

impl<'c, C: GraphicsContextOwner> SubsequenceRecorder<'c, C> {
    /// Source: `subsequence_recorder.h:32-35`.
    pub fn UseCachedSubsequenceIfPossible(
        context: &RefCell<C>,
        client_id: u64,
        client: DisplayItemClientInfo,
        debug: Option<(i32, Arc<str>)>,
    ) -> Option<PaintResult> {
        context.borrow_mut().WithGraphicsContext(|graphics| {
            graphics.UseCachedSubsequenceIfPossible(client_id, client, debug)
        })
    }

    pub fn SetPaintResult(&self, result: PaintResult) {
        let index = self.subsequence_index_;
        self.context_
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.SetSubsequencePaintResult(index, result));
    }

    /// Source: `subsequence_recorder.h:37-41`.
    pub fn new(
        context: &'c RefCell<C>,
        client_id: u64,
        debug: Option<(i32, Arc<str>)>,
    ) -> Self {
        let subsequence_index_ = context
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.BeginSubsequence(client_id, debug));
        Self {
            context_: context,
            subsequence_index_,
        }
    }
}

/// Source: `subsequence_recorder.h:46-48`.
impl<C: GraphicsContextOwner> Drop for SubsequenceRecorder<'_, C> {
    fn drop(&mut self) {
        let index = self.subsequence_index_;
        self.context_
            .borrow_mut()
            .WithGraphicsContext(|graphics| graphics.EndSubsequence(index));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics_context::GraphicsContext;
    use crate::PaintRecording;

    #[test]
    fn empty_scoped_subsequence_is_omitted_on_drop() {
        let mut output = PaintRecording::default();
        let context = RefCell::new(GraphicsContext::new(&mut output));
        {
            let _recorder = SubsequenceRecorder::new(&context, 7, None);
        }
        let subsequences = context.borrow_mut().Finish();
        assert!(subsequences.GetSubsequenceMarkers(7).is_none());
    }
}
