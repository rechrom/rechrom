// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/dom/element.h:231-235
// Only the focus value lives here; Element's default-action and editing
// ranges stay in interaction_default's core/dom/element.rs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionBehaviorOnFocus {
    kReset,
    kRestore,
    kNone,
}
