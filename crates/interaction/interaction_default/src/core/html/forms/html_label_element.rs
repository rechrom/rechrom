/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 *           (C) 2001 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2010 Apple Inc. All rights reserved.
 *           (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/html/forms/html_label_element.h:43-47,66-79,83
// Source: third_party/blink/renderer/core/html/forms/html_label_element.cc:55-111,127-293

use crate::core::dom::element::SelectionBehaviorOnFocus;
use crate::core::dom::focus_params::{FocusParams, FocusTrigger};
use crate::core::html::focus_options::FocusOptions;
use crate::public::mojom::input::focus_type::FocusType;
use std::{cell::Cell, rc::Rc};

/// Geometry/selection facts read after the source's input update at cc:223.
/// The assembly supplies this prepared view at that source query point.
pub struct PreparedLabelSelection {
    pub has_frame: bool,
    pub label_layout_selectable: bool,
    pub selection_is_range: bool,
    pub mouse_down_was_single_click_in_selection: bool,
}
pub struct LabelClickValues {
    pub has_position: bool,
    pub click_count: i32,
}
/// Retained source state independent of the transient DOM/event projection.
#[derive(Default)]
pub struct LabelDefaultState {
    processing_click: Cell<bool>,
}

pub trait LabelDefaultOperations<N> {
    fn Control(&self) -> Option<N>;
    fn RawTarget(&self) -> Option<N>;
    fn ControlContains(&self, control: &N, target: &N) -> bool;
    fn TargetIsInteractiveContent(&self, target: &N) -> bool;
    fn PreparedSelection(&self) -> PreparedLabelSelection;
    fn MouseClickValues(&self) -> Option<LabelClickValues>;
    fn TargetCanStartSelection(&self, target: &N) -> bool;
    fn ControlIsMouseFocusableOrDelegatesFocus(&self, control: &N) -> bool;
    fn FocusControl(&self, control: &N, focus_type: FocusType);
    fn DispatchSimulatedClick(&self, control: &N);
}

/// The label element class. The label is the one `dom::Element`; its default
/// action runs over the live DOM through `LabelDefaultOperations`
/// (DefaultActionsUnit), so the class keeps only its source algorithms.
pub struct HTMLLabelElement;
impl HTMLLabelElement {
    // Source: html_label_element.cc:169-184. Iteration is over the canonical
    // immutable dispatch snapshot, including when identities are opaque ids.
    pub fn IsInteractiveContentInPath<N, L>(
        nodes: impl Iterator<Item = N>,
        label: &L,
        same: impl Fn(&N, &L) -> bool,
        interactive: impl Fn(&N) -> bool,
    ) -> bool {
        for node in nodes {
            if same(&node, label) {
                return false;
            }
            if interactive(&node) {
                return true;
            }
        }
        unreachable!("label must be in its event path")
    }
    // Source html_label_element.cc:268-270. Both the retained node projection
    // and the borrowed Page projection use the same focus transaction values.
    pub fn ControlFocusParams(focus_type: FocusType) -> FocusParams {
        FocusParams::new(
            SelectionBehaviorOnFocus::kRestore,
            focus_type,
            None,
            Rc::new(FocusOptions::default()),
            FocusTrigger::kScript,
        )
    }
    // Source: html_label_element.cc:186-293. Borrowed native identities use
    // this same source transaction, including the synchronous reentry guard.
    pub fn HandleDefaultEventWithOperations<N>(
        state: &LabelDefaultState,
        operations: &dyn LabelDefaultOperations<N>,
        click: bool,
        trusted: bool,
    ) -> bool {
        if !click || state.processing_click.get() {
            return false;
        }
        let Some(control) = operations.Control() else {
            return false;
        };
        let target = operations.RawTarget();
        if let Some(target) = &target {
            if operations.ControlContains(&control, target)
                || operations.TargetIsInteractiveContent(target)
            {
                return false;
            }
        }
        let mut selected = false;
        let selection = operations.PreparedSelection();
        if let Some(mouse) = operations
            .MouseClickValues()
            .filter(|mouse| mouse.has_position)
        {
            if selection.has_frame
                && selection.label_layout_selectable
                && selection.selection_is_range
                && !selection.mouse_down_was_single_click_in_selection
                && target
                    .as_ref()
                    .is_some_and(|target| operations.TargetCanStartSelection(target))
            {
                selected = true;
                if mouse.click_count == 1 {
                    return false;
                }
            }
        }
        state.processing_click.set(true);
        if operations.ControlIsMouseFocusableOrDelegatesFocus(&control) && !selected {
            operations.FocusControl(
                &control,
                if trusted {
                    FocusType::kMouse
                } else {
                    FocusType::kScript
                },
            );
        }
        operations.DispatchSimulatedClick(&control);
        state.processing_click.set(false);
        true
    }
}
