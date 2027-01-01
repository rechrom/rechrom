//! Document-owned state transitions for Blink form controls. Tree changes
//! still use DOMMutation so the frame's resource clients and script observe
//! them. These synchronous writes never call back into Interaction.
//! Chromium core/html/forms/{text_control_element,select_type,spin_button_element,
//! color_input_type,multiple_fields_temporal_input_type_view,form_controller}.cc.
use crate::persistent_document::{AnimationFrameEvent, AnimationFrameEventDetail};
use crate::DocumentInteractionMutation;
use crate::{element_internals::ElementInternalsValue, DOMInputType, DOM};

pub enum ControlMutation<'a> {
    Active(bool),
    ForceUserValid,
    RefreshWillValidate,
    Validity {
        valid: bool,
        in_range: bool,
        out_of_range: bool,
    },
    BeginEdit,
    BeginNumberEdit {
        value: &'a str,
        changed: &'a mut bool,
    },
    TakeChange(&'a mut bool),
    SpinButtonUp(bool),
    ColorPopup(bool),
    FinishColorEdit,
}

pub enum SelectMutation {
    CancelIndex(i32),
    InnerStyle(foundation::Persistent<layout_style::style::computed_style::ComputedStyle>),
    NativePopup(bool),
    PickerPress {
        location: (f32, f32),
        protect_release: bool,
    },
}

pub enum FormStateMutation {
    Restore {
        value: Option<ElementInternalsValue>,
        state: Option<ElementInternalsValue>,
    },
    Files(crate::dom_mutation::DOMFileListValue),
    Reset,
}

pub enum TemporalMutation<'a> {
    Restore(&'a [u16]),
    Edit {
        value: Option<&'a [u16]>,
        fields: crate::DateTimeEditFieldValues,
    },
}

impl ControlMutation<'_> {
    pub fn Emit(self, owner: &std::cell::RefCell<DOM>, id: u64) {
        if let Err(DocumentInteractionMutation::Control(id, local)) =
            DOM::TryEmitInteraction(owner, DocumentInteractionMutation::Control(id, self))
        {
            local.Apply(&mut owner.borrow_mut(), id);
        }
    }
    pub(crate) fn Apply(self, owner: &mut DOM, id: u64) {
        let d = owner.GetDocumentMut();
        let Some(i) = d.FindNodeById(id) else { return };
        match self {
            Self::Active(active) => {
                d.SetElementActive(i, active);
            }
            Self::ForceUserValid => {
                if d.ClassSupportsFormStateRestore(i) {
                    d.ForceControlUserValid(i);
                }
            }
            Self::RefreshWillValidate => {
                d.UpdateControlWillValidate(i);
            }
            Self::Validity {
                valid,
                in_range,
                out_of_range,
            } => {
                d.CommitControlValidity(i, valid);
                d.CommitControlRangeState(i, in_range, out_of_range);
            }
            Self::BeginEdit => d.SetValueBeforeFirstUserEditIfNotSet(i),
            Self::BeginNumberEdit { value, changed } => {
                *changed = value != d.ControlValue(i);
                d.SetValueBeforeFirstUserEditIfNotSet(i);
            }
            Self::TakeChange(changed) => *changed = d.TakeFormControlChangeSinceFirstUserEdit(i),
            Self::SpinButtonUp(up) => {
                if d.SetSpinButtonUpDownStateIsUp(i, up) {
                    owner.InvalidatePaintForNode(id);
                }
            }
            Self::ColorPopup(open) => d.SetColorInputHasOpenedPopup(i, open),
            Self::FinishColorEdit => {
                if d.InputType(i) == Some(DOMInputType::kColor)
                    && d.TakeFormControlChangeSinceFirstUserEdit(i)
                {
                    d.EnqueueAnimationFrameEventRecord(AnimationFrameEvent {
                        node_id: id,
                        event_type: "change",
                        detail: AnimationFrameEventDetail::BubblingEvent,
                    });
                }
            }
        }
    }
}

impl SelectMutation {
    pub fn Emit(self, owner: &std::cell::RefCell<DOM>, id: u64) {
        if let Err(DocumentInteractionMutation::Select(id, local)) =
            DOM::TryEmitInteraction(owner, DocumentInteractionMutation::Select(id, self))
        {
            local.Apply(&mut owner.borrow_mut(), id);
        }
    }
    pub(crate) fn Apply(self, owner: &mut DOM, id: u64) {
        let d = owner.GetDocumentMut();
        let Some(i) = d.FindNodeById(id) else { return };
        match self {
            Self::CancelIndex(index) => d.SetSelectIndexToSelectOnCancel(i, index),
            Self::InnerStyle(style) => d.SetSelectInnerComputedStyle(i, style),
            Self::NativePopup(visible) => {
                if d.Node(i).IsHTMLElement("select") && d.SelectNativePopupIsVisible(i) != visible {
                    d.SetSelectNativePopupIsVisible(i, visible);
                }
            }
            Self::PickerPress {
                location,
                protect_release,
            } => {
                let Some(picker) = d.SelectPickerElement(i) else {
                    return;
                };
                if protect_release {
                    d.SetPopoverPointerdownTarget(Some(d.Node(picker).Id()));
                }
                d.SetPopoverPickerPointerdown(Some((d.NodeHandle(i), location)));
            }
        }
    }
}

impl FormStateMutation {
    pub fn Emit(self, owner: &std::cell::RefCell<DOM>, id: u64) {
        if let Err(DocumentInteractionMutation::FormState(id, local)) =
            DOM::TryEmitInteraction(owner, DocumentInteractionMutation::FormState(id, self))
        {
            local.Apply(&mut owner.borrow_mut(), id);
        }
    }
    pub(crate) fn Apply(self, owner: &mut DOM, id: u64) {
        let d = owner.GetDocumentMut();
        let Some(i) = d.FindNodeById(id) else { return };
        match self {
            Self::Restore { value, state } => {
                d.RestoreElementInternalsFormControlState(i, value, state)
            }
            Self::Files(files) => d.AssignInputFiles(i, files.0),
            Self::Reset => {
                if d.IsFormAssociatedCustomElement(i) {
                    d.EnqueueElementInternalsFormReset(i);
                }
            }
        }
    }
}

impl TemporalMutation<'_> {
    pub fn Emit(self, owner: &std::cell::RefCell<DOM>, id: u64) -> Option<u64> {
        let mut revision = None;
        if let Err(DocumentInteractionMutation::Temporal(id, local, result)) =
            DOM::TryEmitInteraction(
                owner,
                DocumentInteractionMutation::Temporal(id, self, &mut revision),
            )
        {
            *result = local.Apply(&mut owner.borrow_mut(), id);
        }
        revision
    }
    pub(crate) fn Apply(self, owner: &mut DOM, id: u64) -> Option<u64> {
        let d = owner.GetDocumentMut();
        let i = d.FindNodeById(id)?;
        match self {
            Self::Restore(value) => {
                d.SetStoredControlValueUTF16(i, value, false);
                d.SetControlValueDirty(i, true);
            }
            Self::Edit { value, fields } => {
                if let Some(value) = value {
                    d.SetValueBeforeFirstUserEditIfNotSet(i);
                    d.SetStoredControlValueUTF16(i, value, true);
                }
                d.SetControlNeedsValidityCheck(i);
                d.TextControlSetUserEdited(i, true);
                d.SetDateTimeEditFieldValues(i, fields);
            }
        }
        Some(d.ControlValueRevision(i))
    }
}
