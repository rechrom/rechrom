// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Per-pass trace data. No counter is retained on the document.
/// A trace span opened late and closed when its owner goes out of scope.
/// Declared before a group of locals, it is dropped after them, so the span
/// opened by `Begin` at the end of the work covers exactly the destruction
/// of those locals (resolver inputs, per-element scratch), which no other
/// span attributes.
#[derive(Default)]
pub(super) struct DeferredSpan(Option<browser_tracing::Span>);

impl DeferredSpan {
    pub(super) fn Begin(&mut self, category: &'static str, name: &'static str) {
        self.0 = Some(browser_tracing::span(category, name));
    }
}

#[derive(Default)]
pub(super) struct RecalcStats {
    pub custom_pass_through_nodes: usize,
    pub custom_pass_candidates: usize,
    pub custom_pass_rejected_dirty: usize,
    pub custom_pass_rejected_inherited: usize,
    pub custom_pass_rejected_explicit: usize,
    pub custom_pass_rejected_subtree: usize,
    pub custom_pass_rejected_ensure: usize,
    pub custom_pass_rejected_registry: usize,
    pub custom_pass_rejected_parent: usize,
    pub custom_pass_rejected_signature: usize,
    pub custom_pass_rejected_old_custom: usize,
    pub custom_pass_rejected_old_parent: usize,
    pub custom_pass_rejected_dependencies: usize,
    pub custom_pass_rejected_referenced_change: usize,
    pub custom_pass_variable_free: usize,
    pub custom_pass_exact_dependencies: usize,
    pub custom_pass_suppressed: usize,
    pub resolve_dirty: usize,
    pub resolve_inherited: usize,
    pub resolve_inherited_custom: usize,
    pub resolve_explicit: usize,
    pub resolve_subtree: usize,
    pub resolve_missing: usize,
    pub resolve_ensured: usize,
}

impl RecalcStats {
    pub fn Record(&self, update_trace: &mut browser_tracing::Span) {
        update_trace.set(
            "custom_pass_through_nodes",
            self.custom_pass_through_nodes as f64,
        );
        browser_tracing::instant(
            "style",
            "StyleEngine.ResolveReasons",
            &[
                ("dirty", self.resolve_dirty as f64),
                ("inherited", self.resolve_inherited as f64),
                ("inherited_custom", self.resolve_inherited_custom as f64),
                ("explicit", self.resolve_explicit as f64),
                ("subtree", self.resolve_subtree as f64),
                ("missing", self.resolve_missing as f64),
                ("ensured", self.resolve_ensured as f64),
            ],
        );
        browser_tracing::instant(
            "style",
            "StyleEngine.CustomPassBase",
            &[
                ("candidates", self.custom_pass_candidates as f64),
                ("dirty", self.custom_pass_rejected_dirty as f64),
                ("inherited", self.custom_pass_rejected_inherited as f64),
                ("explicit", self.custom_pass_rejected_explicit as f64),
                ("subtree", self.custom_pass_rejected_subtree as f64),
                ("ensure", self.custom_pass_rejected_ensure as f64),
                ("registry", self.custom_pass_rejected_registry as f64),
                ("parent", self.custom_pass_rejected_parent as f64),
            ],
        );
        browser_tracing::instant(
            "style",
            "StyleEngine.CustomPassDependencies",
            &[
                ("signature", self.custom_pass_rejected_signature as f64),
                ("old_custom", self.custom_pass_rejected_old_custom as f64),
                ("old_parent", self.custom_pass_rejected_old_parent as f64),
                (
                    "dependencies",
                    self.custom_pass_rejected_dependencies as f64,
                ),
                (
                    "referenced_change",
                    self.custom_pass_rejected_referenced_change as f64,
                ),
                ("variable_free", self.custom_pass_variable_free as f64),
                ("exact", self.custom_pass_exact_dependencies as f64),
                ("suppressed", self.custom_pass_suppressed as f64),
            ],
        );
    }
}
