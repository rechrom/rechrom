// Copyright 2016 The Chromium Authors
// Copyright 2022 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//! Repeated table sections and fixed-position roots share the same fragment
//! lifecycle. The first pass uses the node's selected layout algorithm.
//! Descendants are copied only once the last repetition is known.
//!
//! ```
//! use fragment_repeater::FragmentRepeaterEngine;
//! use layout_base::layout_registry::LayoutRegistry;
//! use std::sync::Arc;
//!
//! let mut registry = LayoutRegistry::default();
//! registry.algorithms.repeater = Some(Arc::new(FragmentRepeaterEngine));
//! assert!(registry.algorithms.paged.is_none());
//! ```
#![allow(non_snake_case)]

use foundation::{DynamicTo, Member, To};
use layout_base::{
    block_break_token::BlockBreakToken,
    internal::{
        block_node::BlockNode,
        disable_layout_side_effects_scope::DisableLayoutSideEffectsScope,
        fragmentation_utils::FragmentIndex,
        layout_algorithm_set::{IFragmentRepeaterEngine, RepeatableRootParams},
        layout_box::LayoutBox,
    },
    layout_result::LayoutResult,
    physical_box_fragment::PhysicalBoxFragment,
    physical_fragment::PhysicalFragment,
    physical_line_box_fragment::PhysicalLineBoxFragment,
};
use std::ptr::null;

pub struct FragmentRepeaterEngine;

impl IFragmentRepeaterEngine for FragmentRepeaterEngine {
    fn PerformanceOwner(&self) -> &'static str {
        env!("CARGO_PKG_NAME")
    }

    // Blink core/layout/block_node.cc:722-775
    fn LayoutRepeatableRoot(&self, params: RepeatableRootParams<'_>) -> *const LayoutResult {
        let node = params.node;
        let token = params.token;
        let _trace = browser_tracing::span("layout", "fragment_repeater.Repeat");
        let incoming = token.map_or(null(), std::ptr::from_ref);
        debug_assert!(!DisableLayoutSideEffectsScope::IsDisabled());

        let repeated = token.is_some_and(BlockBreakToken::IsRepeated);
        let owner = node.GetLayoutBox();
        let result = if repeated {
            LayoutResult::Clone(unsafe { &*(*owner).GetLayoutResult(0) })
        } else {
            let result = params.LayoutOriginal();
            debug_assert!(box_fragment(unsafe { &*result }).GetBreakToken().is_null());
            result
        };
        let index = FragmentIndex(incoming);
        let fragment = box_fragment(unsafe { &*result });
        let edit = fragment.GetMutableForCloning();
        edit.SetBreakToken(BlockBreakToken::CreateRepeated(node, index as u32));
        if repeated {
            edit.ClearIsFirstForNode();
            // OOFs propagated to an ancestor outside this subtree occur only once.
            edit.ClearPropagatedOOFs();
            unsafe { (*owner).SetLayoutResult(result, index) };
        }
        if !params.ShouldRepeat() {
            self.FinishRepeatableRoot(node);
        }
        result
    }

    // Blink core/layout/block_node.cc:777-797 and fragment_repeater.cc:115-139
    fn FinishRepeatableRoot(&self, node: &BlockNode) {
        let _trace = browser_tracing::span("layout", "fragment_repeater.Finish");
        debug_assert!(!DisableLayoutSideEffectsScope::IsDisabled());
        let owner = unsafe { &mut *node.GetLayoutBox() };
        let count = owner.PhysicalFragmentCount();
        let last = unsafe { &*owner.GetPhysicalFragment(count - 1) };
        last.GetMutableForCloning().SetBreakToken(null());
        owner.FinalizeLayoutResults();
        owner.ClearNeedsLayout();
        for index in 1..count {
            let copy = Repetition {
                first: index == 1,
                last: index + 1 == count,
            };
            copy.clone_children(unsafe { &*owner.GetPhysicalFragment(index) });
        }
        update_break_tokens(owner);
    }
}

fn box_fragment(result: &LayoutResult) -> &PhysicalBoxFragment {
    unsafe { &*To::<PhysicalBoxFragment>(result.GetPhysicalFragment()) }
}

fn actual_break(fragment: &PhysicalBoxFragment) -> Option<&BlockBreakToken> {
    unsafe { fragment.GetBreakToken().as_ref() }.filter(|token| !token.IsRepeated())
}

// Blink core/layout/fragment_repeater.cc:19-30,218-240. The end of the
// original sequence may precede several clones left from a previous pass.
fn last_original(owner: &LayoutBox) -> usize {
    (0..owner.PhysicalFragmentCount())
        .find(|&index| actual_break(unsafe { &*owner.GetPhysicalFragment(index) }).is_none())
        .expect("repeated subtree must have a complete original")
}

// Blink core/layout/fragment_repeater.cc:32-112. Repeated nodes can contain
// their own fragmentation contexts. Anonymous columns have a separate
// sequence and no LayoutBox on which to find the end of that sequence.
fn update_break_tokens(owner: &mut LayoutBox) {
    let node = BlockNode::new(owner);
    let count = owner.PhysicalFragmentCount();
    let mut next_column = 0;
    let mut last_column = None;
    for (index, fragment) in owner.PhysicalFragments().into_iter().enumerate() {
        let sequence = index as u32;
        let token: *const BlockBreakToken = match actual_break(fragment) {
            Some(old) if old.SequenceNumber() != sequence => {
                BlockBreakToken::CreateForBreakInRepeatedFragment(
                    &node,
                    sequence,
                    old.ConsumedBlockSize(),
                    old.IsAtBlockEnd(),
                )
            }
            Some(old) => old,
            None if index + 1 < count => BlockBreakToken::CreateRepeated(&node, sequence),
            None => null(),
        };
        fragment.GetMutableForCloning().SetBreakToken(token);

        if !fragment.IsFragmentationContextRoot() {
            continue;
        }
        for link in fragment.Children() {
            if !link.IsFragmentainerBox() {
                continue;
            }
            let column = unsafe { &*To::<PhysicalBoxFragment>(link.get()) };
            let edit = column.GetMutableForCloning();
            match actual_break(column) {
                Some(old) if old.SequenceNumber() != next_column => {
                    edit.SetBreakToken(BlockBreakToken::CreateForBreakInRepeatedFragment(
                        &node,
                        next_column,
                        old.ConsumedBlockSize(),
                        false,
                    ));
                }
                Some(_) => {}
                None => {
                    edit.SetBreakToken(BlockBreakToken::CreateRepeated(&node, next_column));
                    last_column = Some(column);
                }
            }
            next_column += 1;
        }
    }
    if let Some(column) = last_column {
        column.GetMutableForCloning().SetBreakToken(null());
    }
}

struct Repetition {
    first: bool,
    last: bool,
}

impl Repetition {
    // Blink core/layout/fragment_repeater.cc:141-187
    fn clone_children(&self, fragment: &PhysicalBoxFragment) {
        if fragment.HasItems() {
            for item in unsafe { &*fragment.Items() }.Items() {
                let Some(child) = (unsafe { item.BoxFragment().as_ref() }) else {
                    continue;
                };
                let owner = DynamicTo::<LayoutBox>(child.GetLayoutObject());
                if owner.is_null() {
                    // Non-atomic inline boxes have no independent layout result.
                    continue;
                }
                let cloned = self.repeat(owner, child);
                item.GetMutableForCloning()
                    .ReplaceBoxFragment(unsafe { &*cloned });
            }
        }

        for link in fragment.GetMutableForCloning().Children() {
            let replacement = if let Some(child) =
                unsafe { DynamicTo::<PhysicalBoxFragment>(link.get()).as_ref() }
            {
                if child.IsCSSBox() {
                    self.repeat(To::<LayoutBox>(child.GetLayoutObject()), child)
                        .cast::<PhysicalFragment>()
                } else if child.IsFragmentainerBox() {
                    let cloned = PhysicalBoxFragment::Clone(child);
                    self.clone_children(unsafe { &*cloned });
                    cloned.cast()
                } else {
                    continue;
                }
            } else if link.IsLineBox() {
                let line = unsafe { &*To::<PhysicalLineBoxFragment>(link.get()) };
                PhysicalLineBoxFragment::Clone(line).cast()
            } else {
                continue;
            };
            link.fragment = Member::from_ptr(replacement.cast_mut());
        }
    }

    // Blink core/layout/fragment_repeater.cc:188-240
    fn repeat(
        &self,
        owner: *mut LayoutBox,
        original: &PhysicalBoxFragment,
    ) -> *const PhysicalBoxFragment {
        let owner = unsafe { &mut *owner };
        let index = actual_break(original).map_or_else(
            || last_original(owner),
            |token| token.SequenceNumber() as usize,
        );
        let result = LayoutResult::Clone(unsafe { &*owner.GetLayoutResult(index) });
        let fragment = box_fragment(unsafe { &*result });
        if self.first && fragment.IsFirstForNode() {
            owner.ShrinkLayoutResults(last_original(owner) + 1);
        }
        self.clone_children(fragment);
        fragment.GetMutableForCloning().ClearIsFirstForNode();
        owner.AppendLayoutResult(result);
        if self.last && actual_break(fragment).is_none() {
            update_break_tokens(owner);
            owner.ClearNeedsLayout();
            owner.FinalizeLayoutResults();
        }
        fragment
    }
}
