// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Output of a completed style pass.
#![allow(non_snake_case)]

#[derive(Clone, Copy, Debug, Default)]
pub struct StyleUpdateStats {
    pub resolved_nodes: usize,
    pub changed_nodes: usize,
    pub rule_sets_built: usize,
}

/// The process-wide default sheets and newly parsed document sheets enter
/// through the same style inputs as sheets supplied by an embedder.
pub use crate::{InitializeUserAgentStyleSheets, ParseCSSIn, ParseCSSWithBaseIn};

/// ComputedStyle is published synchronously on each element (element.cc,
/// Element::RecalcOwnStyle). Document owns the changed node sets until
/// layout consumes them. Only the summary and work for other engines move.
#[derive(Default)]
pub struct StyleChangeSet {
    pub impact: crate::StyleUpdateResult,
    pub animation: css_animation_update::CSSAnimationUpdate,
    pub font_pending: bool,
    pub font_metrics_pending: bool,
}

impl StyleChangeSet {
    /// A font retry can update only a subset of the previous pass. Keep the
    /// last animation and transition entry per node, just as CSSAnimations
    /// does before handing off its pending maps. The normal pass just moves.
    pub fn Merge(&mut self, next: Self) {
        self.impact.Merge(next.impact);
        self.font_pending = next.font_pending;
        self.font_metrics_pending = next.font_metrics_pending;
        if self.animation.IsEmpty() {
            self.animation = next.animation;
        } else if !next.animation.IsEmpty() {
            fn merge<T>(old: &mut Vec<T>, new: Vec<T>, id: impl Fn(&T) -> u64) {
                if new.is_empty() { return; }
                let changed: std::collections::HashSet<_> = new.iter().map(&id).collect();
                old.retain(|entry| !changed.contains(&id(entry)));
                old.extend(new);
            }
            merge(&mut self.animation.elements, next.animation.elements, |e| e.node_id);
            merge(&mut self.animation.transitions, next.animation.transitions, |t| t.node_id);
        }
    }
}
