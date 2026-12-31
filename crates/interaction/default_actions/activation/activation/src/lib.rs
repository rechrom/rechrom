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
//! Blink activation target selection and HTMLInputElement's pre/post listener hooks.
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! Source: core/html/forms/html_input_element.cc:1566-1600,1709-1711
//! html_label_element.cc:186-284.
#![allow(non_snake_case)]

pub use checkable_activation::{
    CheckableActivationEngine, CheckableInput, CheckableKind, ClickHandlingState,
    ICheckableActivationEngine, ICheckableFrame,
};
pub use keyboard_activation::{
    ActivationKey, IKeyboardActivationEngine, IKeyboardActivationFrame, IRadioNavigationEngine,
    IRadioNavigationFrame, KeyboardActivationEngine, KeyboardActivationEvent,
    KeyboardActivationInput, KeyboardActivationResult, KeyboardActivationTarget, RadioArrow,
    RadioNavigationEngine, RadioNavigationInput,
};
pub use label_activation::{
    ILabelActivationEngine, ILabelActivationFrame, LabelActivationEngine, LabelActivationInput,
    LabelActivationState,
};
pub use summary_activation::{
    ISummaryActivationEngine, ISummaryActivationFrame, SummaryAction, SummaryActivationEngine,
    SummaryActivationEvent, SummaryActivationInput, SummaryTarget,
};

/// Element-specific facts for Node::HasActivationBehavior. The dispatcher
/// owns path traversal and asks about one candidate at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationTarget {
    Pseudo { interactive: bool },
    Disabled,
    Anchor { link: bool },
    Label,
    Summary,
    Button,
    Input,
    Other,
}

/// Read afresh at each hook. A click listener can replace the input type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationInputType {
    Checkbox,
    Radio,
    Other,
}

pub struct ActivationInput<'a> {
    pub node: u64,
    pub kind: ActivationInputType,
    pub frame: &'a dyn IActivationFrame,
}

// Kept: HTMLInputElement and Event operations, implemented by interaction_default.
pub trait IActivationFrame: ICheckableFrame {
    fn IsPrimaryClick(&self) -> bool;
    fn IsImplicitSubmissionTextInput(&self) -> bool;
    fn StopPropagation(&self);
    fn SetDefaultHandled(&self);
}

// Kept: Node activation virtuals installed by the Page in interaction_default.
pub trait IActivationEngine {
    fn HasActivationBehavior(&self, node: u64, target: ActivationTarget) -> bool;
    fn LegacyPreActivationBehavior(
        &self,
        input: &ActivationInput<'_>,
    ) -> Option<ClickHandlingState>;
    fn RunActivationBehavior(&self, input: &ActivationInput<'_>, state: &ClickHandlingState);
    fn HandleSummary(&self, input: &SummaryActivationInput<'_>) -> bool;
    fn HandleLabelClick(&self, input: &LabelActivationInput<'_>) -> bool;
    fn HandleKey(&self, input: &KeyboardActivationInput<'_>) -> KeyboardActivationResult;
}

pub struct ActivationEngine {
    checkable: Box<dyn ICheckableActivationEngine>,
    label: Box<dyn ILabelActivationEngine>,
    keyboard: Box<dyn IKeyboardActivationEngine>,
    summary: Box<dyn ISummaryActivationEngine>,
}

impl ActivationEngine {
    pub fn new(
        checkable: Box<dyn ICheckableActivationEngine>,
        label: Box<dyn ILabelActivationEngine>,
        keyboard: Box<dyn IKeyboardActivationEngine>,
        summary: Box<dyn ISummaryActivationEngine>,
    ) -> Self {
        Self {
            checkable,
            label,
            keyboard,
            summary,
        }
    }
}

impl Default for ActivationEngine {
    fn default() -> Self {
        Self::new(
            Box::new(CheckableActivationEngine),
            Box::new(LabelActivationEngine),
            Box::new(KeyboardActivationEngine::default()),
            Box::new(SummaryActivationEngine),
        )
    }
}

impl ActivationInput<'_> {
    fn Checkable(&self) -> Option<CheckableInput<'_>> {
        let kind = match self.kind {
            ActivationInputType::Checkbox => CheckableKind::Checkbox,
            ActivationInputType::Radio => CheckableKind::Radio,
            ActivationInputType::Other => return None,
        };
        Some(CheckableInput {
            node: self.node,
            kind,
            frame: self.frame,
        })
    }
}

impl IActivationEngine for ActivationEngine {
    fn HasActivationBehavior(&self, _node: u64, target: ActivationTarget) -> bool {
        use ActivationTarget::*;
        match target {
            Pseudo { interactive } => interactive,
            Anchor { link } => link,
            // HTMLLabelElement::HasActivationBehavior (cc:281-283).
            // Resolve Control() only at default-action time, after listeners.
            Label => true,
            // html_summary_element.cc:206-208. Main-summary status
            // gates the default handler, not activation eligibility.
            Summary => true,
            Button | Input => true,
            Disabled | Other => false,
        }
    }

    fn LegacyPreActivationBehavior(
        &self,
        input: &ActivationInput<'_>,
    ) -> Option<ClickHandlingState> {
        let frame = input.frame;
        if frame.IsImplicitSubmissionTextInput() {
            frame.StopPropagation();
            return None;
        }
        if !frame.IsPrimaryClick() {
            return None;
        }
        self.checkable.WillDispatchClick(&input.Checkable()?)
    }

    fn RunActivationBehavior(&self, input: &ActivationInput<'_>, state: &ClickHandlingState) {
        // Listeners can change type. Re-project the live input at completion.
        let Some(checkable) = input.Checkable() else {
            return;
        };
        self.checkable.DidDispatchClick(&checkable, state);
        input.frame.SetDefaultHandled();
    }

    fn HandleSummary(&self, input: &SummaryActivationInput<'_>) -> bool {
        match self.summary.Action(input) {
            SummaryAction::Ignore => false,
            SummaryAction::Keyboard => input.frame.HandleKeyboardActivation(),
            SummaryAction::ToggleOpen => {
                input.frame.ToggleOpen();
                true
            }
        }
    }
    fn HandleLabelClick(&self, input: &LabelActivationInput<'_>) -> bool {
        self.label.HandleClick(input)
    }
    fn HandleKey(&self, input: &KeyboardActivationInput<'_>) -> KeyboardActivationResult {
        self.keyboard.HandleKey(input)
    }
}
