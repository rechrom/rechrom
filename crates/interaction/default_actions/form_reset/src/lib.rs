/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 *           (C) 1999 Antti Koivisto (koivisto@kde.org)
 *           (C) 2001 Dirk Mueller (mueller@kde.org)
 * Copyright (C) 2004, 2005, 2006, 2007, 2008, 2009 Apple Inc. All rights
 * reserved.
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
// Source: third_party/blink/renderer/core/html/forms/html_form_element.cc:1077-1110
#![allow(non_snake_case)]

mod control;
use dom::dom_mutation::DOMMutation;
use dom::input_value::DOMInputValueMode;
use dom::persistent_document::DOMInputType;
use std::cell::RefCell;

/// The Document retains only the forms currently inside reset(). Nested
/// resets of other forms are allowed, including during a reset listener.
#[derive(Default)]
pub struct FormResetState {
    active: RefCell<Vec<u64>>,
}

struct ResetScope<'a>(&'a FormResetState);

impl FormResetState {
    fn Enter(&self, form: u64) -> Option<ResetScope<'_>> {
        let mut active = self.active.borrow_mut();
        if active.contains(&form) {
            return None;
        }
        active.push(form);
        Some(ResetScope(self))
    }
}

impl Drop for ResetScope<'_> {
    fn drop(&mut self) {
        self.0.active.borrow_mut().pop();
    }
}

/// A synchronous reset uses the frame's live mutation and event destinations.
pub struct FormResetInput<'a> {
    pub form: u64,
    pub document: &'a RefCell<dom::DOM>,
    pub state: &'a FormResetState,
    pub emit_mutation: &'a dyn Fn(&DOMMutation),
    pub frame: &'a dyn IFormResetFrame,
}

// Kept: HTMLFormElement::reset calls EventTarget, InputType, HTMLSelectElement
// and ChromeClient through the frame that started the action.
pub trait IFormResetFrame {
    /// True when the cancelable, bubbling reset event was allowed to proceed.
    fn DispatchReset(&self, form: u64) -> bool;
    fn InputValueMode(&self, kind: DOMInputType) -> DOMInputValueMode;
    fn DidResetControlValue(&self, node: u64);
    fn ResetSelect(&self, node: u64);
    fn CancelActiveTool(&self, form: u64);
    fn FormElementReset(&self, form: u64);
}

// Kept: the Page supplies HTMLFormElement::reset for script and both
// button activation paths (html_form_element.cc:1077-1110).
pub trait IFormResetEngine {
    fn Reset(&self, input: &FormResetInput<'_>);
}
pub struct FormResetEngine;

impl IFormResetEngine for FormResetEngine {
    fn Reset(&self, input: &FormResetInput<'_>) {
        {
            let Some(_scope) = input.state.Enter(input.form) else {
                return;
            };
            if !input.frame.DispatchReset(input.form) {
                return;
            }
            // A reset listener can change form association. Take the listed
            // identities after dispatch. The Document publishes a fresh Rc
            // on a membership change, so callbacks cannot mutate this list.
            let controls = input.Read(input.form, |d, i| d.ListedFormControlNodeIds(i));
            if let Some(controls) = controls {
                for &node in controls.iter() {
                    input.ResetControl(node);
                }
            }
            input.frame.CancelActiveTool(input.form);
        }
        // Blink clears is_in_reset_ before notifying ChromeClient.
        input.frame.FormElementReset(input.form);
    }
}
