//! The frame editing owner a hit node hands on (`FrameView::editing_positions`:
//! PositionForPoint, CaretPosition, FrameSelection::Contains and EventHandler's
//! cursor queries). Interaction's EditingUnit answers them for the frame's
//! current Document over the frame's FrameHost; this assembly only lends
//! the frame Document's Interaction owner.
use super::*;
use interaction::embedder::editing::ResidentEditingPositionQueries;

/// Node::GetDocument().GetFrame()'s editing owners for `doc`: its frame
/// Interaction's EditingUnit, or none for a Document no Interaction serves.
pub(super) fn EditingPositions(doc: &FrameDocument) -> Rc<dyn ResidentEditingPositionQueries> {
    match doc.Interaction() {
        Some(interaction) => interaction.EditingPositions(),
        None => Rc::new(interaction::embedder::editing::DetachedEditingPositions),
    }
}
