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
#![allow(non_snake_case)]

use std::cell::RefCell;

/// Only labels currently forwarding clicks in this document need state.
/// A nested click on another label is allowed. Never hold a borrow while
/// focus or simulated click dispatch can run script.
#[derive(Default)]
pub struct LabelActivationState {
    processing: RefCell<Vec<u64>>,
}

struct Forwarding<'a>(&'a LabelActivationState);

impl Drop for Forwarding<'_> {
    fn drop(&mut self) {
        self.0.processing.borrow_mut().pop();
    }
}

pub struct LabelActivationInput<'a> {
    pub label: u64,
    pub trusted: bool,
    pub state: &'a LabelActivationState,
    pub frame: &'a dyn ILabelActivationFrame,
}

// Kept: HTMLLabelElement's DOM, selection, focus and simulated-click effects.
pub trait ILabelActivationFrame {
    fn Control(&self) -> Option<u64>;
    fn RawTarget(&self) -> Option<u64>;
    fn ControlContains(&self, control: u64, target: u64) -> bool;
    fn HasInteractiveContentInPath(&self) -> bool;
    fn UpdateStyleAndLayout(&self);
    fn PositionedClickCount(&self) -> Option<i32>;
    fn LabelIsSelectable(&self) -> bool;
    fn SelectionIsRange(&self) -> bool;
    fn MouseDownWasSingleClickInSelection(&self) -> bool;
    fn TargetCanStartSelection(&self, target: u64) -> bool;
    fn ControlIsMouseFocusableOrDelegatesFocus(&self, control: u64) -> bool;
    fn FocusControl(&self, control: u64, trusted: bool);
    fn DispatchSimulatedClick(&self, control: u64);
}

// Kept: HTMLLabelElement::DefaultEventHandlerInternal (html_label_element.cc:191-279).
pub trait ILabelActivationEngine {
    fn HandleClick(&self, input: &LabelActivationInput<'_>) -> bool;
}

pub struct LabelActivationEngine;

impl ILabelActivationEngine for LabelActivationEngine {
    fn HandleClick(&self, input: &LabelActivationInput<'_>) -> bool {
        if input.state.processing.borrow().contains(&input.label) {
            return false;
        }
        let frame = input.frame;
        let Some(control) = frame.Control() else {
            return false;
        };
        let target = frame.RawTarget();
        if target.is_some_and(|target| {
            frame.ControlContains(control, target) || frame.HasInteractiveContentInPath()
        }) {
            return false;
        }

        frame.UpdateStyleAndLayout();
        let mut selected = false;
        if let Some(count) = frame.PositionedClickCount() {
            selected = frame.LabelIsSelectable()
                && frame.SelectionIsRange()
                && !frame.MouseDownWasSingleClickInSelection()
                && target.is_some_and(|id| frame.TargetCanStartSelection(id));
            // Drag selection suppresses forwarding. Multiple clicks still
            // activate the control without moving focus off selected text.
            if selected && count == 1 {
                return false;
            }
        }

        input.state.processing.borrow_mut().push(input.label);
        let _forwarding = Forwarding(input.state);
        if !selected && frame.ControlIsMouseFocusableOrDelegatesFocus(control) {
            frame.FocusControl(control, input.trusted);
        }
        frame.DispatchSimulatedClick(control);
        true
    }
}
