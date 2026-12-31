//! Blink BoxFragmentPainter hit testing over a borrowed physical fragment.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! core/paint/box_fragment_painter.cc:376-393,2243-2259.
#![allow(non_snake_case)]

mod box_fragment_painter;

use box_fragment_painter::{BoxFragmentPainter, InlineCursor, NodeAtPointInFragment};
use interaction_hit_testing_core::resident::traversal::{
    FragmentEntry, FragmentHitTest, IFragmentHitTestEngine, TraversalHitResult,
};

pub struct FragmentHitTestEngine;

impl IFragmentHitTestEngine for FragmentHitTestEngine {
    fn HitTest(&self, query: &FragmentHitTest<'_>, result: &mut TraversalHitResult<'_>) -> bool {
        let FragmentHitTest {
            fragment,
            entry,
            location,
            offset,
            phase,
        } = *query;
        match entry {
            FragmentEntry::Layer => {
                NodeAtPointInFragment(fragment, location, offset, phase, result)
            }
            // LayoutBlock already checked intersection in local coordinates.
            FragmentEntry::Block => {
                BoxFragmentPainter::new(fragment).NodeAtPoint(result, location, offset, phase)
            }
            FragmentEntry::Inline {
                container,
                item_index,
                inline_root_offset,
            } => {
                let item = container.At(item_index);
                let cursor = InlineCursor::ForInlineBox(container, item_index);
                BoxFragmentPainter::WithInlineItem(fragment, cursor, &item)
                    .NodeAtPointWithInlineRoot(result, location, offset, inline_root_offset, phase)
            }
        }
    }
}
