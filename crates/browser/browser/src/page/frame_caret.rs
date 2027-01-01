//! The Page's call into each frame's FrameCaret::UpdateAppearance
//! (frame_caret.cc, drag_caret.cc, layout_selection.cc Commit): the caret,
//! drag caret and selection paint invalidation run in Interaction per
//! LocalFrame, the main frame and every iframe alike; the Page only asks for
//! the update once per lifecycle and per input, notes that editing paint is
//! dirty and requests the BeginFrame that paints it.

impl super::lifecycle::PageLifecycle<'_> {
    /// FrameCaret::UpdateAppearance for every frame of the Page, in frame-
    /// tree order; `restart` restarts the caret blink
    /// (FrameCaret::ResetBlinking after a key, text, composition, focus or
    /// mouse-down input).
    pub(super) fn UpdateFramesAppearance(&mut self, restart: bool) {
        let Some(engine) = self.state.InteractionEngine() else { return };
        let frames: Vec<u64> = self
            .state
            .MainFrame()
            .FramesInTreeOrder()
            .iter()
            .map(|frame| frame.state.Identity())
            .collect();
        let mut changed = false;
        for frame in frames {
            changed |= engine.UpdateAppearance(frame, restart);
        }
        if changed {
            // UpdateCursorFeedback runs after the immediate input
            // lifecycle; a composition-only or caret-only change can be the
            // first work for the next visual update, as FrameCaret and
            // LayoutSelection schedule it in Blink.
            self.state.paint_resources_dirty.set(true);
            self.RequestBeginFrameIfNeeded();
        }
    }

    /// Whether any frame's caret appearance inputs changed outside the
    /// rendering lifecycle (the blink timer fired, or the selection, focused
    /// element or drag caret moved): only then does a deferred task turn
    /// update the carets; every other update belongs to the BeginMainFrame.
    pub(super) fn FramesNeedAppearanceUpdate(&self) -> bool {
        let Some(engine) = self.state.InteractionEngine() else { return false };
        self.state
            .MainFrame()
            .FramesInTreeOrder()
            .iter()
            .any(|frame| engine.NeedsAppearanceUpdate(frame.state.Identity()))
    }
}
