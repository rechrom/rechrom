use super::PersistentDocument;
use crate::style_document::IStyleDocument;
pub use style_contracts::values::{StyleChangeType, StyleDirtyFlags};
// DOM callers and injected style documents share the same node bits.
impl PersistentDocument {
    pub fn GetStyleChangeType(&self, node: usize) -> StyleChangeType {
        self.arena[node].style_flags.GetStyleChangeType()
    }
    pub fn NeedsStyleRecalc(&self, node: usize) -> bool {
        self.GetStyleChangeType(node) != StyleChangeType::NoStyleChange
    }
    pub fn SetNeedsStyleRecalc(&self, node: usize, change: StyleChangeType) {
        self.GetDirtyTraverser().SetNeedsStyleRecalc(node, change);
    }
    pub fn NeedsStyleInvalidation(&self, node: usize) -> bool {
        self.arena[node].style_flags.NeedsStyleInvalidation()
    }
    pub fn ChildNeedsStyleInvalidation(&self, node: usize) -> bool {
        self.arena[node].style_flags.ChildNeedsStyleInvalidation()
    }
}
