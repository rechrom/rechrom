//! Document-local IDs and value replies after the focus lifecycle barrier.
// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// core/page/focus_controller.cc:369-928,946-1110,1176-1752,
// core/page/grid_focusgroup_structure_info.h:36-145 and .cc:20-486.
use layout::result::LayoutFocusNavigationFacts;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FocusNavigationNode(pub u64);
type Node = FocusNavigationNode;

#[derive(Clone, Copy)]
pub enum GridQuery {
    ColumnCount,
    PreviousCellInRow(Node),
    NextCellInRow(Node),
    FirstCellInRow(Node),
    LastCellInRow(Node),
    ColumnIndexForCell(Node),
    PreviousCellInColumn(Node),
    NextCellInColumn(Node),
    FirstCellInColumn(u32),
    LastCellInColumn(u32),
    PreviousRow(Node),
    NextRow(Node),
    FirstRow,
    LastRow,
    RowForCell(Node),
}
pub enum GridResult {
    Node(Option<Node>),
    Index(u32),
}

/// One candidate in Element::ReadingFlowChildren (element.cc:877-939).
/// None excludes non-elements, pseudo-elements and unresolved IDs from
/// sequential navigation. Zero is a valid CSS reading-order.
#[derive(Clone, Copy)]
pub struct ReadingFlowItem {
    pub node: FocusNavigationNode,
    pub order: Option<i32>,
}

impl ReadingFlowItem {
    pub fn new(node: FocusNavigationNode) -> Self {
        Self { node, order: None }
    }
}

/// The provider resolves the IDs in the request's original document.
/// The sort and navigation policy belong to the caller.
pub enum FocusQuery<'a> {
    Facts {
        node: FocusNavigationNode,
        result: &'a mut Option<LayoutFocusNavigationFacts>,
    },
    ReadingFlowNodes {
        node: FocusNavigationNode,
        result: &'a mut Vec<u64>,
    },
    ReadingOrder {
        items: &'a mut [ReadingFlowItem],
    },
    Grid {
        root: FocusNavigationNode,
        query: GridQuery,
        result: &'a mut Option<GridResult>,
    },
}
