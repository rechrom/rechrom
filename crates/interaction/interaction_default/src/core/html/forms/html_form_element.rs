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
// This module owns only the translated interaction transaction flags. DOM owns
// the form, its live listed-elements collection, controls and attribute values.

use interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult;
use interaction_event_dispatch::core::fileapi::{form_data::FormData, form_data_object::FormDataObject};
// The live DOM form for one synchronous transaction, as each algorithm below
// reads it: its listed-elements collection (identities stay with the DOM
// collection owner; controls are named by DOM id) and the individual control,
// event and frame effects. Source validation order is independent of DOM
// storage; identities are snapshotted before invalid listeners reenter.
use crate::default_actions_unit::form_validation::Form as FormValidation;
use crate::default_actions_unit::input_types::{
    FormDataAdmission, PageFormEntries, PageFormReset, PageFormUserValidity,
    PageImplicitSubmission, PageRequestSubmit,
};
use std::cell::Cell;
use std::rc::Rc;

/// Source html_form_element.h:364 and cc:1045-1074. Retained by the form;
/// the DOM and the entry data stay in their original owners.
#[derive(Default)]
pub struct FormEntryListState {
    constructing: Cell<bool>,
}
/// Source html_form_element.h:362-364. Both submission entry points and
/// ConstructEntryList use this one form-owned transaction state. The state
/// outlives synchronous listener reentry and contains no DOM/navigation copy.
#[derive(Default)]
pub struct FormSubmissionState {
    is_submitting: Cell<bool>,
    in_user_js_submit_event: Cell<bool>,
    entry_list: FormEntryListState,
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
    pub fn EntryList(&self) -> &FormEntryListState {
        &self.entry_list
    }
    // Source html_form_element.cc:638-640.
    pub fn PreparationIsBlocked(&self) -> bool {
        self.is_submitting.get() || self.in_user_js_submit_event.get()
    }
    // Source html_form_element.cc:901-912, in source short-circuit order.
    pub fn SchedulingIsBlocked(&self) -> bool {
        self.entry_list.constructing.get() || self.is_submitting.get()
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
/// An owning continuation for ConstructEntryList's AutoReset lifetime. Layout
/// input is borrowed only while entries are appended; event dispatch happens
/// after the embedding releases that borrow. Dropping an abandoned transaction
/// restores both source flags.
pub struct PendingFormEntryList {
    state: Rc<FormSubmissionState>,
    activated: Option<Rc<Cell<bool>>>,
    data: Rc<FormDataObject>,
}
impl Drop for PendingFormEntryList {
    fn drop(&mut self) {
        if let Some(activated) = &self.activated {
            activated.set(false);
        }
        self.state.entry_list.constructing.set(false);
    }
}
impl PendingFormEntryList {
    pub(crate) fn Finish(self, operations: &PageFormEntries<'_, '_>) -> Rc<FormData> {
        operations.DispatchFormData(self.data.clone());
        self.data.Read(|data| Rc::new(data.clone()))
    }
}
#[derive(Default)]
pub struct FormResetState {
    in_reset: Cell<bool>,
}

pub struct FormControlValidity {
    pub valid: bool,
    pub unhandled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubmitMethod {
    Get,
    Post,
    Dialog,
}
pub type CancelSubmission = Box<dyn FnOnce()>;

/// HTMLFormElement's submission, validation and reset algorithms over the
/// live DOM form; the per-form transaction state lives in FormSubmissionState
/// and FormResetState, retained by the default-action state.
pub struct HTMLFormElement;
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
impl HTMLFormElement {
    // Source html_form_element.cc:1045-1074. The admission error is a typed
    // missing host input; the native projection above is infallible.
    pub(crate) fn ConstructEntryListWithOperations(
        state: &FormEntryListState,
        submitter: Option<u64>,
        encoding: &str,
        operations: &PageFormEntries<'_, '_>,
    ) -> Result<Option<Rc<FormDataObject>>, FormDataAdmission> {
        if state.constructing.get() {
            return Ok(None);
        }
        let data = FormDataObject::new(FormData::WithEncoding(encoding));
        let _scope = FlagScope::Set(&state.constructing, true);
        struct Activated<'a, 'b, 'c>(&'a PageFormEntries<'b, 'c>, Option<u64>);
        impl Drop for Activated<'_, '_, '_> {
            fn drop(&mut self) {
                if let Some(control) = &self.1 {
                    self.0.SetActivatedSubmit(control, false);
                }
            }
        }
        if let Some(control) = &submitter {
            operations.SetActivatedSubmit(control, true);
        }
        let _activated = Activated(operations, submitter);
        Self::AppendEntryListWithOperations(&data, operations)?;
        operations.DispatchFormData(data.clone());
        Ok(Some(data))
    }
    /// Same source entry loop as ConstructEntryList, with the original flag
    /// lifetime retained through the later formdata dispatch.
    pub(crate) fn PrepareEntryListWithOperations(
        state: Rc<FormSubmissionState>,
        activated: Option<Rc<Cell<bool>>>,
        encoding: &str,
        operations: &PageFormEntries<'_, '_>,
    ) -> Result<Option<PendingFormEntryList>, FormDataAdmission> {
        if state.entry_list.constructing.replace(true) {
            return Ok(None);
        }
        if let Some(activated) = &activated {
            activated.set(true);
        }
        let pending = PendingFormEntryList {
            state,
            activated,
            data: FormDataObject::new(FormData::WithEncoding(encoding)),
        };
        Self::AppendEntryListWithOperations(&pending.data, operations)?;
        Ok(Some(pending))
    }
    fn AppendEntryListWithOperations(
        data: &FormDataObject,
        operations: &PageFormEntries<'_, '_>,
    ) -> Result<(), FormDataAdmission> {
        for control in operations.ListedElements() {
            if !operations.IsDisabledForFormData(&control) {
                data.Mutate(|data| operations.AppendToFormData(&control, data))?;
            }
            if operations.IsNonEmptyPasswordControl(&control) {
                data.Mutate(|data| data.SetContainsPasswordData(true));
            }
        }
        Ok(())
    }
    // Source: html_form_element.cc:552-590. Shared by resident form owners and
    // opaque live-DOM ids; no form tree or validation algorithm is copied.
    pub(crate) fn SubmitImplicitlyWithOperations(
        operations: &PageImplicitSubmission<'_, '_>,
        from_implicit_submission_trigger: bool,
    ) {
        let mut submission_trigger_count = 0;
        for control in operations.ListedElements() {
            if operations.IsNativeFormControl(&control) {
                if operations.CanBeSuccessfulSubmitButton(&control) {
                    if operations.IsSuccessfulSubmitButton(&control) {
                        operations.DispatchSimulatedClick(&control);
                        return;
                    }
                    if from_implicit_submission_trigger {
                        return;
                    }
                } else if operations.CanTriggerImplicitSubmission(&control) {
                    submission_trigger_count += 1;
                }
                continue;
            }
            if let Some(disabled) = operations.SubmitBehaviorIsEffectivelyDisabled(&control) {
                if !disabled {
                    operations.DispatchSimulatedClick(&control);
                    return;
                }
                if from_implicit_submission_trigger {
                    return;
                }
            }
        }
        if from_implicit_submission_trigger && submission_trigger_count == 1 {
            operations.PrepareForSubmission();
        }
    }
    pub(crate) fn ValidateInteractivelyWithOperations(
        operations: &FormValidation<'_, '_>,
    ) -> bool {
        for control in operations.ListedElements() {
            operations.HideVisibleValidationMessage(&control);
        }
        let mut unhandled = Vec::new();
        if !Self::CheckInvalidControlsWithOperations(operations, Some(&mut unhandled)) {
            return true;
        }
        operations.PrepareValidation();
        for control in unhandled {
            if operations.ValidationAnchorOrHostIsFocusable(&control) {
                operations.ShowValidationMessage(&control);
                break;
            }
        }
        false
    }

    // Source cc:692-698: expose user-valid/user-invalid before the validation
    // bypass decision, including forms carrying novalidate.
    pub(crate) fn ExposeUserValidityWithOperations(operations: &PageFormUserValidity<'_, '_>) {
        for control in operations.ListedElements() {
            if operations.HasState(&control) {
                operations.ForceUserValid(&control);
            }
        }
    }

    pub(crate) fn RequestSubmitWithOperations(
        submitter: Option<u64>,
        operations: &PageRequestSubmit<'_, '_>,
    ) -> Result<(), RequestSubmitError> {
        if let Some(control) = &submitter {
            if !operations.IsNativeFormControl(control)
                || !operations.CanBeSuccessfulSubmitButton(control)
            {
                return Err(RequestSubmitError::NotSubmitButton);
            }
            if !operations.IsOwnedByForm(control) {
                return Err(RequestSubmitError::NotOwnedByForm);
            }
        }
        operations.PrepareForSubmission(submitter);
        Ok(())
    }
    // Source: html_form_element.cc:1077-1110. Retain the source reentry flag,
    // freeze listed-element identities before the first control reset callback.
    pub(crate) fn ResetWithOperations(state: &FormResetState, operations: &PageFormReset<'_, '_>) {
        if state.in_reset.get() || !operations.HasFrame() {
            return;
        }
        state.in_reset.set(true);
        if operations.DispatchReset() != DispatchEventResult::kNotCanceled {
            state.in_reset.set(false);
            return;
        }
        let elements: Vec<_> = operations.ListedElements().collect();
        for control in elements {
            if operations.IsNativeFormControl(&control) {
                operations.ResetControl(&control);
            } else if operations.IsElementInternals(&control) {
                operations.EnqueueFormResetCallback(&control);
            }
        }
        operations.CancelActiveTool();
        state.in_reset.set(false);
        if operations.HasPage() {
            operations.FormElementReset();
        }
    }
    // Source cc:1497-1532: ownership is checked again after each invalid
    // callback; a listener may move a control into a different form.
    pub(crate) fn CheckInvalidControlsWithOperations(
        operations: &FormValidation<'_, '_>,
        mut unhandled: Option<&mut Vec<u64>>,
    ) -> bool {
        let elements: Vec<_> = operations.ListedElements().collect();
        let mut invalid_controls_count = 0;
        for control in elements {
            if !operations.IsOwnedByForm(&control) || !operations.ShouldCheckValidity(&control) {
                continue;
            }
            let result = operations.CheckValidity(&control, unhandled.is_some());
            if result.unhandled {
                if let Some(unhandled) = unhandled.as_deref_mut() {
                    unhandled.push(control.clone());
                }
            }
            if !result.valid && operations.IsOwnedByForm(&control) {
                invalid_controls_count += 1;
            }
        }
        invalid_controls_count != 0
    }

}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestSubmitError {
    NotSubmitButton,
    NotOwnedByForm,
}
impl RequestSubmitError {
    pub fn message(self) -> &'static str {
        match self {
            Self::NotSubmitButton => "The specified element is not a submit button.",
            Self::NotOwnedByForm => "The specified element is not owned by this form element.",
        }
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
