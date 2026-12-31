use crate::{draw_mode::DrawMode, ViewTransitionToken};
use std::collections::BTreeSet;

/// The regular and capture walks borrow the same token set for this frame.
#[derive(Clone, Copy, Debug)]
pub struct AppendQuadsContext<'a> {
    pub draw_mode: DrawMode,
    pub capture_view_transition_tokens: &'a BTreeSet<ViewTransitionToken>,
    pub for_view_transition_capture: bool,
}

impl<'a> AppendQuadsContext<'a> {
    pub fn new(
        draw_mode: DrawMode,
        capture_view_transition_tokens: &'a BTreeSet<ViewTransitionToken>,
        for_view_transition_capture: bool,
    ) -> Self {
        Self {
            draw_mode,
            capture_view_transition_tokens,
            for_view_transition_capture,
        }
    }
}
