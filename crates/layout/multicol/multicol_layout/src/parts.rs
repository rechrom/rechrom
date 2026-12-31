// Copyright 2017 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in ../../../third_party/LICENSE.chromium.
//
// Source: Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// third_party/blink/renderer/core/layout/column_layout_algorithm.cc:37-222.

use foundation::{DynamicTo, Member, UnsupportedLayout};
use layout_base::{
    block_break_token::BlockBreakToken,
    box_fragment_builder::BoxFragmentBuilder,
    break_token::BreakToken,
    internal::{
        block_node::BlockNode,
        break_appeal::{kBreakAppealPerfect, BreakAppeal},
    },
};
use layout_geometry::geometry::logical_offset::LogicalOffset;
use std::ptr;

pub(super) enum MulticolPart {
    Columns(*const BlockBreakToken),
    Spanner(BlockNode, *const BlockBreakToken),
}

impl MulticolPart {
    // column_layout_algorithm.cc:666-685,1194-1214. A part that already
    // has a token keeps it. An unvisited spanner needs a break before it.
    pub fn Defer(self, builder: &mut BoxFragmentBuilder) {
        let (node, appeal) = match self {
            Self::Columns(token) | Self::Spanner(_, token) if !token.is_null() => {
                builder.AddBreakToken(token.cast(), false);
                return;
            }
            Self::Spanner(node, _) => (node, kBreakAppealPerfect),
            Self::Columns(_) => (builder.Node(), BreakAppeal::kBreakAppealLastResort),
        };
        builder.AddBreakBeforeChild(node.into(), Some(appeal), false, LogicalOffset::default());
    }
}

// Borrow the parent's ordered tokens for this pass. A newly discovered
// group of sibling spanners takes precedence over its saved column token.
pub(super) struct MulticolPartWalker<'a> {
    container: BlockNode,
    incoming: std::slice::Iter<'a, Member<BreakToken>>,
    spanner: Option<BlockNode>,
    column: Option<*const BlockBreakToken>,
}

impl<'a> MulticolPartWalker<'a> {
    // column_layout_algorithm.cc:63-77. Begin with an anonymous column
    // even before a leading spanner. A finished box can instead resume
    // with no children when its own fixed height spans more fragments.
    pub fn new(container: BlockNode, previous: Option<&'a BlockBreakToken>) -> Self {
        let tokens = previous
            .map(BlockBreakToken::ChildBreakTokens)
            .unwrap_or_default();
        let first = tokens.is_empty() && !previous.is_some_and(BlockBreakToken::HasSeenAllChildren);
        Self {
            container,
            incoming: tokens.iter(),
            spanner: None,
            column: first.then_some(ptr::null()),
        }
    }

    // column_layout_algorithm.cc:125-143.
    pub fn MoveToSpanner(&mut self, spanner: BlockNode, column: *const BlockBreakToken) {
        self.incoming = [].iter();
        self.spanner = Some(spanner);
        self.column = (!column.is_null()).then_some(column);
    }

    // column_layout_algorithm.cc:145-155. Positioning may have appended
    // an additional column just before this group of spanners.
    pub fn UpdateNextColumnBreakToken(&mut self, builder: &BoxFragmentBuilder) {
        if let Some(last) = builder.Children().last() {
            if last.IsColumnBox() && !last.GetBreakToken().is_null() {
                self.column = Some(foundation::To::<BlockBreakToken>(last.GetBreakToken()));
            }
        }
    }
}

impl Iterator for MulticolPartWalker<'_> {
    type Item = MulticolPart;

    // column_layout_algorithm.cc:157-222. Tokens from a previous outer
    // fragment already enumerate the spanners and the column after them.
    fn next(&mut self) -> Option<Self::Item> {
        if let Some(child) = self.incoming.next() {
            let token = DynamicTo::<BlockBreakToken>(child.Get());
            let node = unsafe { token.as_ref() }
                .expect("multicol part must be a block")
                .InputNode();
            if node.EqualsBlockNode(&self.container) {
                return Some(MulticolPart::Columns(token));
            }
            if !node.IsColumnSpanAll() {
                std::panic::panic_any(UnsupportedLayout::new(
                    "multicol: parallel positioned tokens are not translated",
                ));
            }
            return Some(MulticolPart::Spanner(node, token));
        }
        if let Some(node) = self.spanner.take() {
            let sibling = node.NextSibling();
            if sibling.is_non_null() && sibling.IsColumnSpanAll() {
                self.spanner = Some(BlockNode::from(sibling));
            }
            return Some(MulticolPart::Spanner(node, ptr::null()));
        }
        self.column.take().map(MulticolPart::Columns)
    }
}
