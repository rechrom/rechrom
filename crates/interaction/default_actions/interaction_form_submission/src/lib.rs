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
// Source: third_party/blink/renderer/core/html/forms/html_form_element.h:105-112,117,127-134,198,209-210,237,242,269,359-364,372
// Source: third_party/blink/renderer/core/html/forms/html_form_element.cc:527-537,552-590,592-1043,1077-1110,1485-1532
#![allow(non_snake_case)]
mod navigation;
pub use interaction_event_dispatch::core::dom::events::scoped_event_queue::EventQueueScope;
use navigation::Destination;
pub use navigation::{
    FormSubmissionAttributes, FormSubmissionParameters, FormSubmissionScheduling, SubmitMethod,
};
use std::{
    cell::{Cell, Ref},
    rc::Rc,
};

/// One scheduled submission. Only a deferred entry list or a listener can
/// extend the form guard beyond this call. The task version also invalidates
/// earlier navigations when submission ends in a dialog or a sandbox check.
#[derive(Clone)]
pub struct ScheduledSubmission {
    pub scope: Rc<OwnedFormSubmissionScope>,
    pub task: FormSubmissionTaskToken,
}

/// Source html_form_element.h:362-364. Both submission entry points and
/// ConstructEntryList use this one form-owned transaction state. The state
/// outlives synchronous listener reentry and contains no DOM/navigation copy.
#[derive(Default)]
pub struct FormSubmissionState {
    is_submitting: Cell<bool>,
    in_user_js_submit_event: Cell<bool>,
    constructing_entries: Cell<bool>,
    scheduled_submission: Rc<Cell<u64>>,
}
/// The source AutoReset lifetime; the previous value is restored before the
/// enclosing dialog EventQueueScope flushes events.
pub struct FormSubmissionScope<'a> {
    _scope: FlagScope<'a>,
}
/// Source AutoReset retained across a Page lifecycle handoff. Clones share
/// one exit point; abandonment restores the original form owner's flag.
pub struct OwnedFormSubmissionScope {
    state: Rc<FormSubmissionState>,
    previous: bool,
}
impl Drop for OwnedFormSubmissionScope {
    fn drop(&mut self) {
        self.state.is_submitting.set(self.previous);
    }
}
/// Opaque source form task version. The lease does not retain a form, DOM,
/// frame or callback; a later submission invalidates every earlier lease.
#[derive(Clone, Debug)]
pub struct FormSubmissionTaskToken {
    version: u64,
    // frame.cc:639-653 retains FormSubmission until the posted task runs.
    // Keep its version alive even if the originating form leaves the tree.
    owner: Rc<Cell<u64>>,
}
impl FormSubmissionTaskToken {
    pub fn IsCurrent(&self) -> bool {
        self.owner.get() == self.version
    }
}
impl FormSubmissionState {
    pub fn BeginScheduledSubmission(&self) -> FormSubmissionTaskToken {
        let version = self
            .scheduled_submission
            .get()
            .checked_add(1)
            .expect("form submission task version");
        self.scheduled_submission.set(version);
        FormSubmissionTaskToken {
            version,
            owner: self.scheduled_submission.clone(),
        }
    }
    // Source html_form_element.cc:638-640.
    pub fn PreparationIsBlocked(&self) -> bool {
        self.is_submitting.get() || self.in_user_js_submit_event.get()
    }
    // Source html_form_element.cc:901-912, in source short-circuit order.
    pub fn SchedulingIsBlocked(&self) -> bool {
        self.constructing_entries.get() || self.is_submitting.get()
    }
    // Source html_form_element.cc:700-701, lifetime ends at cc:817.
    pub fn EnterSubmitEvent(&self) -> FormSubmissionScope<'_> {
        FormSubmissionScope {
            _scope: FlagScope::Set(&self.in_user_js_submit_event, true),
        }
    }
    pub fn EnterOwnedSubmission(self: &Rc<Self>) -> Rc<OwnedFormSubmissionScope> {
        Rc::new(OwnedFormSubmissionScope {
            state: self.clone(),
            previous: self.is_submitting.replace(true),
        })
    }
    // Source html_form_element.cc:916; lives through Create and finish effects.
    pub fn EnterSubmission(&self) -> FormSubmissionScope<'_> {
        FormSubmissionScope {
            _scope: FlagScope::Set(&self.is_submitting, true),
        }
    }
}
struct FlagScope<'a> {
    flag: &'a Cell<bool>,
    old: bool,
}
impl<'a> FlagScope<'a> {
    fn Set(flag: &'a Cell<bool>, value: bool) -> Self {
        Self {
            flag,
            old: flag.replace(value),
        }
    }
}
impl Drop for FlagScope<'_> {
    fn drop(&mut self) {
        self.flag.set(self.old);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestSubmitError {
    NotSubmitButton,
    NotOwnedByForm,
    Unavailable,
}
impl RequestSubmitError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unavailable => "Form submission is unavailable.",
            Self::NotSubmitButton => "The specified element is not a submit button.",
            Self::NotOwnedByForm => "The specified element is not owned by this form element.",
        }
    }
}

/// Guard ConstructEntryList through formdata dispatch, including synchronous
/// new FormData(form) reentry (html_form_element.cc:1045-1074).
pub struct OwnedEntryListScope(Rc<FormSubmissionState>);
impl Drop for OwnedEntryListScope {
    fn drop(&mut self) {
        self.0.constructing_entries.set(false);
    }
}
impl FormSubmissionState {
    pub fn EnterEntryList(self: Rc<Self>) -> Option<OwnedEntryListScope> {
        if self.constructing_entries.replace(true) {
            return None;
        }
        Some(OwnedEntryListScope(self))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormSubmissionTrigger {
    Script,
    Request,
    Activation,
    Implicit { from_trigger: bool },
}

pub struct FormSubmissionInput<'a> {
    pub form: u64,
    pub submitter: Option<u64>,
    pub trigger: FormSubmissionTrigger,
    pub frame: &'a dyn IFormSubmissionFrame,
}

pub enum ImplicitControl {
    SubmitButton { disabled: bool },
    Trigger,
    Other,
}

// Kept: HTMLFormElement's live control, event and navigation services
// (html_form_element.cc:552-590,638-817,901-916).
pub trait IFormSubmissionFrame {
    fn State(&self) -> Option<Rc<FormSubmissionState>>;
    fn IsConnected(&self) -> bool;
    fn IsSandboxed(&self) -> bool;
    fn CheckSubmitter(&self, control: u64) -> Result<(), RequestSubmitError>;
    fn ListedElements(&self) -> Rc<Vec<u64>>;
    fn ImplicitControl(&self, control: u64) -> ImplicitControl;
    fn DispatchSimulatedClick(&self, control: u64);
    fn ForceUserValid(&self, control: u64);
    fn SkipValidation(&self, submitter: Option<u64>) -> bool;
    fn ValidateInteractively(&self) -> bool;
    fn DispatchSubmit(&self, submitter: Option<u64>) -> bool;
    fn BeginEventQueueScope(&self) -> EventQueueScope<'_>;
    fn Document(&self) -> Ref<'_, dom::Document>;
    fn HasTransientUserActivation(&self) -> bool;
    fn CloseDialog(&self, submitter: Option<u64>);
    fn PrepareNavigation(
        &self,
        submission: &ScheduledSubmission,
        parameters: FormSubmissionParameters,
        encoding: &'static str,
    );
}

// Kept: requestSubmit, activation, implicit submission and submit share
// the Page's HTMLFormElement submission policy (html_form_element.cc).
pub trait IFormSubmissionEngine {
    fn Submit(&self, input: &FormSubmissionInput<'_>) -> Result<(), RequestSubmitError>;
}

pub struct FormSubmissionEngine;

impl IFormSubmissionEngine for FormSubmissionEngine {
    fn Submit(&self, input: &FormSubmissionInput<'_>) -> Result<(), RequestSubmitError> {
        use FormSubmissionTrigger::*;
        let frame = input.frame;
        match input.trigger {
            Request => {
                if let Some(control) = input.submitter {
                    frame.CheckSubmitter(control)?;
                }
            }
            Implicit { from_trigger } if !input.SubmitImplicitly(from_trigger) => return Ok(()),
            _ => {}
        }
        let Some(state) = frame.State() else {
            return Ok(());
        };
        // Script submit() skips preparation, but still honors the form's
        // ConstructEntryList and submission guards.
        let prepare = input.trigger != Script;
        if (prepare && state.PreparationIsBlocked()) || !frame.IsConnected() {
            return Ok(());
        }
        if prepare {
            if frame.IsSandboxed() {
                return Ok(());
            }
            // html_form_element.cc:692-698 exposes user validity even for novalidate.
            for &control in frame.ListedElements().iter() {
                frame.ForceUserValid(control);
            }
            // End the submit-event scope before ScheduleFormSubmission.
            let _scope = state.EnterSubmitEvent();
            if !frame.SkipValidation(input.submitter) && !frame.ValidateInteractively() {
                return Ok(());
            }
            if !frame.DispatchSubmit(input.submitter) {
                return Ok(());
            }
        }
        if !state.SchedulingIsBlocked() {
            self.Schedule(&state, input);
        }
        Ok(())
    }
}

impl FormSubmissionEngine {
    // HTMLFormElement::ScheduleFormSubmission, html_form_element.cc:901-952.
    // Drop the submitting guard before the event queue flushes dialog events.
    fn Schedule(&self, state: &Rc<FormSubmissionState>, input: &FormSubmissionInput<'_>) {
        let frame = input.frame;
        let _events = frame.BeginEventQueueScope();
        let submission = ScheduledSubmission {
            scope: state.EnterOwnedSubmission(),
            task: state.BeginScheduledSubmission(),
        };
        // FormSubmission::Create, form_submission.cc:262-272. The dialog
        // method never builds an entry list or emits formdata.
        // Release the document before closing a dialog or running formdata.
        match self.Destination(input) {
            Some(Destination::Dialog) => frame.CloseDialog(input.submitter),
            Some(Destination::Navigation(parameters, encoding)) if !frame.IsSandboxed() => {
                frame.PrepareNavigation(&submission, parameters, encoding);
            }
            _ => {}
        }
    }
}

impl FormSubmissionInput<'_> {
    // html_form_element.cc:552-590. A simulated click re-enters via the
    // submit button's own activation, which listeners may cancel.
    fn SubmitImplicitly(&self, from_trigger: bool) -> bool {
        let mut triggers = 0;
        for &id in self.frame.ListedElements().iter() {
            match self.frame.ImplicitControl(id) {
                ImplicitControl::SubmitButton { disabled: false } => {
                    self.frame.DispatchSimulatedClick(id);
                    return false;
                }
                ImplicitControl::SubmitButton { disabled: true } if from_trigger => return false,
                ImplicitControl::Trigger => triggers += 1,
                _ => {}
            }
        }
        from_trigger && triggers == 1
    }
}
#[cfg(test)]
mod continuation_tests {
    use super::*;
    #[test]
    fn submission_continuation_blocks_reentry_until_last_owner_exits() {
        let state = Rc::new(FormSubmissionState::default());
        let transaction = state.EnterOwnedSubmission();
        let continuation = transaction.clone();
        drop(transaction);
        assert!(state.PreparationIsBlocked());
        assert!(state.SchedulingIsBlocked());
        drop(continuation);
        assert!(!state.PreparationIsBlocked());
        assert!(!state.SchedulingIsBlocked());
    }
}
