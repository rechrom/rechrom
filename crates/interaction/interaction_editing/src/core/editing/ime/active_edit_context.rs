// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: core/editing/ime/edit_context.h:181; editor_key_bindings.cc:93-97.
/// Identity-bearing capability of the active source EditContext. The IME
/// controller retains the original object; absence is not a boolean mirror.
/// The full EditContext API remains with that object's owning implementation.
// Kept: upward facet, EditContext (core/editing/ime/edit_context.h) is a script-created object; impl belongs in webapi, none bound yet, so the active context is always absent.
// Its producer is EditContext::Focus (edit_context.cc), which calls
// InputMethodController::SetActiveEditContext once webapi has the EditContext
// interface and Element.editContext (ElementEditContextFocus in dom_values).
pub trait ActiveEditContext {
    fn InsertText(&self, text: &[u16]) -> bool;
    // Source editor_command.cc:2163-2178. These are virtual operations of the
    // same admitted EditContext, not flags cached by Editor/Browser.
    fn DeleteBackward(&self);
    fn DeleteForward(&self);
    fn DeleteWordBackward(&self);
    fn DeleteWordForward(&self);
}
