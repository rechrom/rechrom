//! Native read-only leaves for EventHandler's keyboard context-menu placement.
//! Source event_handler.cc:153-165,2239-2382; editing_utilities.cc:1247-1258.
//! The caller borrows FrameSelection's current endpoints and prepared Layout;
//! VisibleSelection and the original LayoutNode queries own canonicalization.
use super::*;

pub use interaction_query::positions::{
    NonLocatedCaret, NonLocatedSelection, NonLocatedSelectionFlags,
};

impl EditingPositionContext<'_> {
    fn MenuLayout(&self) -> Option<LayoutOutput<'_>> {
        use dom::document_lifecycle::LifecycleState;
        let state = self.document.Lifecycle().GetState();
        if state < LifecycleState::LayoutClean || state >= LifecycleState::Stopping {
            return None;
        }
        self.layout
    }

    pub fn ElementVisibleBoundsInLocalRoot(&self, node: u64) -> Option<gfx::Rect> {
        Some(
            self.MenuLayout()?
                .Node(node)
                .map_or_else(gfx::Rect::default, |node| {
                    node.ElementVisibleBoundsInLocalRoot()
                }),
        )
    }

    pub fn ElementOutlineRectsInRootFrame(&self, node: u64) -> Option<Vec<gfx::Rect>> {
        Some(
            self.MenuLayout()?
                .Node(node)
                .map_or_else(Vec::new, |node| node.ElementOutlineRectsInRootFrame()),
        )
    }

    // EnclosingAnchorElement follows DOM ancestors, including the starting node.
    fn LinkAncestor(&self, start: &Position<u64>) -> Option<usize> {
        let mut index = self.document.FindNodeById(*start.AnchorNode()?)?;
        while !self.document.IsLinkForEditing(index) {
            index = self.document.Node(index).Parent()?;
        }
        Some(index)
    }

    fn OrderedEndpoints<'a>(
        &self,
        visible: &'a VisibleSelection<u64>,
    ) -> Option<(&'a Position<u64>, &'a Position<u64>)> {
        if visible.anchor.IsNull() || visible.focus.IsNull() {
            return None;
        }
        Some(
            if compare_positions::CompareDOMPositions(self, &visible.anchor, &visible.focus)
                == Some(Ordering::Greater)
            {
                (&visible.focus, &visible.anchor)
            } else {
                (&visible.anchor, &visible.focus)
            },
        )
    }

    // drag_controller.cc:1175-1188. Selecting a link at a caret needs no caret rectangles.
    pub(crate) fn EditableLinkAtCaret(&self, selection: DOMSelection) -> Option<DOMSelection> {
        self.MenuLayout()?;
        let visible = self.VisibleDOMSelection(selection);
        let (start, end) = self.OrderedEndpoints(&visible)?;
        if !start.IsEquivalent(self, end) {
            return None;
        }
        self.RootEditableElementOf(start)?;
        let link = self.document.Node(self.LinkAncestor(start)?);
        Some(DOMSelection {
            anchor: EditingPosition::new(link.Id(), 0),
            focus: EditingPosition::new(link.Id(), link.Children().len()),
            affinity: EditingTextAffinity::Downstream,
        })
    }

    pub fn NonLocatedSelection(
        &self,
        selection: Option<DOMSelection>,
    ) -> Option<NonLocatedSelection> {
        let layout = self.MenuLayout()?;
        let Some(selection) = selection else {
            return Some(NonLocatedSelection::default());
        };
        let visible = self.VisibleDOMSelection(selection);
        let Some((start, end)) = self.OrderedEndpoints(&visible) else {
            return Some(NonLocatedSelection::default());
        };
        let is_caret = start.IsEquivalent(self, end);
        let flags = NonLocatedSelectionFlags {
            is_range: !is_caret,
            has_editable_root: self.RootEditableElementOf(start).is_some(),
            is_caret,
        };
        let caret = |position: &Position<u64>| -> Option<NonLocatedCaret> {
            let native = NativePosition(position, visible.affinity)?;
            let node = layout.Node(native.position.node_id?)?;
            let editing_offset = position.ComputeEditingOffset(self).min(i32::MAX as usize) as i32;
            // LocalCaretRect's writing mode can differ from the anchor at an inline boundary.
            let (quad, empty, horizontal) = node.CaretQuadEmptyAndHorizontal(
                &native,
                Default::default(),
                editing_offset,
                node.CaretBarWidth(),
            );
            (!empty).then(|| NonLocatedCaret {
                absolute_rect: gfx::ToEnclosingRect(quad.BoundingBox()),
                horizontal,
            })
        };
        let first = caret(start);
        Some(NonLocatedSelection {
            flags,
            start: first,
            end: if start == end { first } else { caret(end) },
            anchor: self
                .LinkAncestor(start)
                .map(|index| self.document.Node(index).Id()),
        })
    }
}
