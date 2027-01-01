//! Arena-qualified hit positions and the two native position operations.
// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// core/layout/hit_test_result.cc:203-280.
pub use ::layout::values::{
    EditingPositionAnchorType as HitTestPositionAnchor, EditingTextAffinity as HitTestTextAffinity,
};

/// Blink's PositionWithAffinity (hit_test_result.cc:203-280) names a live
/// anchor Node. An absent position is None, never a second null anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitTestPositionData {
    pub node: dom::Node,
    pub offset: usize,
    pub anchor: HitTestPositionAnchor,
    pub affinity: HitTestTextAffinity,
}

impl HitTestPositionData {
    /// A selection callback may reenter layout or replace the Document.
    /// Validate both the arena and ownerDocument before using a local id.
    pub fn IndexIn(self, document: &dom::Document) -> Option<usize> {
        let index = self.node.Index(document)?;
        (document.NodeDocumentHandle(index) == document.RootHandle()).then_some(index)
    }

    pub fn ResolveIn(
        self,
        document: &dom::Document,
    ) -> Option<::layout::values::EditingPositionWithAffinity> {
        self.IndexIn(document)?;
        Some(::layout::values::EditingPositionWithAffinity {
            position: ::layout::values::EditingPosition::WithAnchor(
                self.node.Id(),
                self.offset,
                self.anchor,
            ),
            affinity: self.affinity,
        })
    }
}

// Source: hit_test_result.cc:221-244,273-278
// These are requests to the existing editing owner, retaining its returned
// PositionWithAffinity rather than constructing a parallel editing model.
#[derive(Clone, Copy, Debug)]
pub enum CaretPositionQuery {
    NodeOffsetZeroDefaultAffinity,
    FirstMostForward,
    LastMostBackward,
    FirstInOrBefore,
}

pub enum HitPositionSource {
    Point {
        point: foundation::PhysicalOffset,
        move_to_horizontal_boundary: bool,
    },
    Caret(CaretPositionQuery),
}
