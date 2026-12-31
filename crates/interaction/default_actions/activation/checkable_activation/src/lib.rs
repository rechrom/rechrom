/*
 * Copyright (C) 2010 Google Inc. All rights reserved.
 * Copyright (C) 2011 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions are
 * met:
 *
 *     * Redistributions of source code must retain the above copyright
 * notice, this list of conditions and the following disclaimer.
 *     * Redistributions in binary form must reproduce the above
 * copyright notice, this list of conditions and the following disclaimer
 * in the documentation and/or other materials provided with the
 * distribution.
 *     * Neither the name of Google Inc. nor the names of its
 * contributors may be used to endorse or promote products derived from
 * this software without specific prior written permission.
 *
 * THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
 * "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
 * LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
 * A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
 * OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
 * SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
 * LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
 * DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
 * THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
/*
 * Copyright (C) 2005, 2011 Apple Inc. All rights reserved.
 * Copyright (C) 2010 Google Inc. All rights reserved.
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
//! Checkbox and radio state transitions on either side of listener dispatch.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/forms/checkbox_input_type.cc:73-125, radio_input_type.cc:251-315.
#![allow(non_snake_case)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckableKind {
    Checkbox,
    Radio,
}

/// InputTypeView::ClickHandlingState (input_type_view.h:65-72).
/// Only the dispatcher retains this value across listener reentry.
#[derive(Debug, Default)]
pub struct ClickHandlingState {
    pub checked: bool,
    pub indeterminate: bool,
    pub checked_radio_button: Option<u64>,
}

// Kept: live HTMLInputElement operations supplied by interaction_default.
pub trait ICheckableFrame {
    fn Checked(&self) -> bool;
    fn Indeterminate(&self) -> bool;
    fn CheckedRadioButtonForGroup(&self) -> Option<u64>;
    fn SetChecked(&self, checked: bool);
    fn SetIndeterminate(&self, value: bool);
    fn RestoreChecked(&self, checked: bool);
    fn RestoreRadioIfInSameGroup(&self, previous: u64);
    fn DefaultPreventedOrHandled(&self) -> bool;
    fn CommitChange(&self);
}

pub struct CheckableInput<'a> {
    pub node: u64,
    pub kind: CheckableKind,
    pub frame: &'a dyn ICheckableFrame,
}

// Kept: Blink InputTypeView::WillDispatchClick and DidDispatchClick.
pub trait ICheckableActivationEngine {
    fn WillDispatchClick(&self, input: &CheckableInput<'_>) -> Option<ClickHandlingState>;
    fn DidDispatchClick(&self, input: &CheckableInput<'_>, state: &ClickHandlingState);
}

pub struct CheckableActivationEngine;

impl ICheckableActivationEngine for CheckableActivationEngine {
    fn WillDispatchClick(&self, input: &CheckableInput<'_>) -> Option<ClickHandlingState> {
        let frame = input.frame;
        match input.kind {
            CheckableKind::Checkbox => {
                let state = ClickHandlingState {
                    checked: frame.Checked(),
                    indeterminate: frame.Indeterminate(),
                    checked_radio_button: None,
                };
                frame.SetChecked(!state.checked);
                frame.SetIndeterminate(false);
                Some(state)
            }
            CheckableKind::Radio => {
                let state = ClickHandlingState {
                    checked: frame.Checked(),
                    indeterminate: false,
                    checked_radio_button: frame.CheckedRadioButtonForGroup(),
                };
                frame.SetChecked(true);
                Some(state)
            }
        }
    }

    fn DidDispatchClick(&self, input: &CheckableInput<'_>, state: &ClickHandlingState) {
        let frame = input.frame;
        let canceled = frame.DefaultPreventedOrHandled();
        match input.kind {
            CheckableKind::Checkbox if canceled => {
                frame.SetIndeterminate(state.indeterminate);
                frame.RestoreChecked(state.checked);
            }
            CheckableKind::Checkbox => frame.CommitChange(),
            CheckableKind::Radio if canceled => {
                // A listener can change the previous radio's group or type.
                if let Some(previous) = state.checked_radio_button {
                    frame.RestoreRadioIfInSameGroup(previous);
                } else {
                    frame.RestoreChecked(false);
                }
            }
            CheckableKind::Radio => {
                if state.checked != frame.Checked() {
                    frame.CommitChange();
                }
            }
        }
    }
}
