//! StyleEngine's compiled WebVTT stylesheet clients. The RuleSet cache lives
//! below the resolver that reads it (`style_resolve::vtt_style`).
use std::rc::Rc;

pub use style_resolve::vtt_style::VTTStyleSheetRules;

/// The original StyleEngine text_tracks_ weak membership. The adapter holds
/// only a weak reference to that track and borrows its current sheet vector.
pub trait TextTrackStyleOwner {
    fn IsAlive(&self) -> bool;
    fn OwnerNodeId(&self) -> Option<u64>;
    fn VisitStyleSheets(&self, visitor: &mut dyn FnMut(&Rc<cssom::CSSStyleSheet>));
}
