use super::{
    editor::{FallbackFieldOrder, TemporalInputType},
    history,
    locale::TemporalFieldLayout,
    precision, ITemporalInputSession, NumberTypeParser, TemporalFocus, TemporalInput,
    TemporalInputLocaleData, TemporalKey,
};
use dom::DOMInputType as T;
use input_values::kind::{IsTemporal, SourceType};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) struct Editors {
    numbers: NumberTypeParser,
    locale: RefCell<Option<Rc<TemporalInputLocaleData>>>,
    temporal: RefCell<HashMap<dom::Node, Rc<RefCell<TemporalInputType>>>>,
}
impl Editors {
    pub(super) fn new(numbers: NumberTypeParser) -> Self {
        Self {
            numbers,
            locale: RefCell::new(None),
            temporal: RefCell::new(HashMap::new()),
        }
    }
    fn Owner(&self, d: &dom::Document, i: usize) -> Rc<RefCell<TemporalInputType>> {
        let kind = SourceType(d.InputType(i).expect("temporal input"));
        let revision = d.ControlValueRevision(i);
        let value = d.ControlValueUTF16(i);
        let owner = self
            .temporal
            .borrow_mut()
            .entry(d.NodeHandle(i))
            .or_insert_with(|| {
                Rc::new(RefCell::new(TemporalInputType::new(kind, &value, revision)))
            })
            .clone();
        owner.borrow_mut().SynchronizeValue(kind, &value, revision);
        let minimum = d
            .Node(i)
            .AttributeValueUTF16Slice("min")
            .unwrap_or_default();
        let maximum = d
            .Node(i)
            .AttributeValueUTF16Slice("max")
            .unwrap_or_default();
        let value_attribute = d
            .Node(i)
            .AttributeValueUTF16Slice("value")
            .unwrap_or_default();
        let step = d
            .Node(i)
            .FindAttribute("step")
            .map_or("", |a| a.value.as_str());
        if !owner
            .borrow()
            .NeedsLayout(minimum, maximum, value_attribute, step)
        {
            return owner;
        }
        let (seconds, milliseconds) =
            precision::TemporalPrecision(kind, &value, minimum, step, &self.numbers);
        let layout =
            self.locale.borrow().as_ref().and_then(|locale| {
                locale.FieldLayout(d.InputType(i).unwrap(), seconds, milliseconds)
            });
        let mut layout = layout
            .filter(|layout| !layout.order.is_empty())
            .unwrap_or_else(|| TemporalFieldLayout {
                order: FallbackFieldOrder(kind, seconds, milliseconds),
                month_labels: Vec::new(),
                ampm_labels: Vec::new(),
                current_year: None,
            });
        owner
            .borrow_mut()
            .SetFieldOrder(std::mem::take(&mut layout.order), &minimum, step);
        let (editor_step, base) =
            precision::TemporalEditorStep(kind, &minimum, &value_attribute, step, &self.numbers);
        owner.borrow_mut().ConfigureFields(
            &maximum,
            &value_attribute,
            editor_step,
            base,
            layout.month_labels,
            layout.ampm_labels,
            layout.current_year,
        );
        owner
    }
}
impl ITemporalInputSession for Editors {
    fn SetLocale(&self, locale: Rc<TemporalInputLocaleData>) {
        *self.locale.borrow_mut() = Some(locale);
        for owner in self.temporal.borrow().values() {
            owner.borrow_mut().InvalidateLayout();
        }
    }
    fn DidCommitValue(&self, identity: dom::Node, kind: T, value: &[u16], revision: u64) {
        if IsTemporal(kind) {
            let source = SourceType(kind);
            let temporal = self
                .temporal
                .borrow_mut()
                .entry(identity)
                .or_insert_with(|| {
                    Rc::new(RefCell::new(TemporalInputType::new(
                        source, value, revision,
                    )))
                })
                .clone();
            temporal
                .borrow_mut()
                .SynchronizeValue(source, value, revision);
        } else {
            self.temporal.borrow_mut().remove(&identity);
        }
    }

    fn HasBadInput(&self, d: &dom::Document, i: usize, value: &[u16]) -> bool {
        self.Owner(d, i).borrow().HasBadInput(value)
    }
    fn SaveFields(&self, d: &dom::Document, i: usize) -> Option<Vec<Rc<[u16]>>> {
        d.InputType(i)
            .is_some_and(IsTemporal)
            .then(|| history::SaveFormControlState(&self.Owner(d, i).borrow().Fields()))
    }
    fn RestoreFields(&self, input: TemporalInput<'_>, state: &[Rc<[u16]>]) -> bool {
        let node = input.node;
        let Some(owner) = input
            .Read(node, |d, i| {
                d.InputType(i)
                    .is_some_and(IsTemporal)
                    .then(|| self.Owner(d, i))
            })
            .flatten()
        else {
            return false;
        };
        owner
            .borrow_mut()
            .RestoreFields(history::RestoreFormControlState(state));
        let value = owner.borrow().Value();
        {
            let mut document = input.document.borrow_mut();
            let d = document.GetDocumentMut();
            let Some(i) = d.FindNodeById(node) else {
                return true;
            };
            d.SetStoredControlValueUTF16(i, &value, false);
            d.SetControlValueDirty(i, true);
            owner.borrow_mut().DidCommitValue(d.ControlValueRevision(i));
        }

        input.frame.InvalidateValidity(node);
        true
    }
    fn Focus(&self, input: TemporalInput<'_>, focus: TemporalFocus) {
        let fields = input.FieldSpans();
        if fields.is_empty() {
            return;
        }
        // DateTimeEditElement::FocusByOwner and FocusOnNextFocusableField(0).
        match focus {
            TemporalFocus::Backward => {
                input.frame.AdvanceBackward();
                return;
            }
            TemporalFocus::Other(Some(old))
                if fields.iter().any(|(id, _)| *id == old) && input.frame.FocusField(old) =>
            {
                return
            }
            _ => {}
        }
        for (id, _) in fields {
            if input.frame.FocusField(id) {
                break;
            }
        }
    }
    // The focused DateTimeEditElement field's keydown / keypress default
    // (DateTimeFieldElement::DefaultKeyboardEventHandler). `field` is the
    // DateTimeFieldElement the event is at; the field it shows becomes the
    // edited field, and a key that moves to another field moves focus to that
    // field's element (DateTimeEditElement::FocusOnNextField /
    // FocusOnPreviousField).

    fn HandleKey(
        &self,
        input: TemporalInput<'_>,
        field: u64,
        key: TemporalKey<'_>,
        handled: &dyn Fn(),
    ) {
        let Some((owner, readonly, old_value)) = input
            .Read(input.node, |d, i| {
                if d.IsDisabledFormControl(i) || !d.InputType(i).is_some_and(IsTemporal) {
                    return None;
                }
                Some((
                    self.Owner(d, i),
                    d.Node(i).FindAttribute("readonly").is_some(),
                    d.ControlValueUTF16(i),
                ))
            })
            .flatten()
        else {
            return;
        };
        let pseudo = input.Read(field, |d, i| d.DateTimeFieldPseudo(i)).flatten();
        let index = pseudo.and_then(|pseudo| owner.borrow().FieldIndexForPseudo(pseudo));
        if let Some(index) = index {
            owner.borrow_mut().SetFocusedFieldIndex(index);
        }
        let field_before = owner.borrow().FocusedFieldIndex();
        let consumed = match key {
            TemporalKey::Down { key, alt } => owner.borrow_mut().HandleKeydown(key, alt, readonly),
            TemporalKey::Press {
                code,
                timestamp,
                modified: false,
            } if !readonly => {
                let digit = match self.locale.borrow().as_ref() {
                    Some(locale) => locale.ConvertFromLocalizedDigit(code),
                    None => code.checked_sub('0' as u32).filter(|digit| *digit <= 9),
                };
                let settings = input.frame.TypeAheadSettings();
                let mut editor = owner.borrow_mut();
                editor.HandleSymbol(code, timestamp, settings)
                    || digit.is_some_and(|digit| editor.HandleDigit(digit))
            }
            _ => false,
        };
        if !consumed {
            return;
        }
        handled();
        let new_value = owner.borrow().Value();
        let changed = old_value.as_ref() != new_value.as_slice();
        {
            let mut document = input.document.borrow_mut();
            let d = document.GetDocumentMut();
            let Some(i) = d.FindNodeById(input.node) else {
                return;
            };
            // MultipleFieldsTemporalInputTypeView::EditControlValueChanged
            // (multiple_fields_temporal_input_type_view.cc:205-222): an
            // empty value staying empty, or an unchanged one, only needs a
            // validity check; a new value is HTMLInputElement::
            // SetNonAttributeValueByUserEdit, which first records the value
            // before the first user edit.
            if changed {
                d.SetValueBeforeFirstUserEditIfNotSet(i);
                d.SetStoredControlValueUTF16(i, &new_value, true);
            }
            d.SetControlNeedsValidityCheck(i);
            d.TextControlSetUserEdited(i, true);
            owner.borrow_mut().DidCommitValue(d.ControlValueRevision(i));
            // The edited field shows its own (possibly partial) value:
            // DateTimeNumericFieldElement::SetValueAsInteger ->
            // UpdateVisibleValue, after the owner's value update.
            let fields = owner.borrow().Fields();
            let value = |field: Option<u32>| field.map(i64::from);
            d.SetDateTimeEditFieldValues(
                i,
                dom::DateTimeEditFieldValues {
                    year: value(fields.year),
                    month: value(fields.month),
                    day: value(fields.day),
                    week: value(fields.week),
                    hour: value(fields.hour),
                    minute: value(fields.minute),
                    second: value(fields.second),
                    millisecond: value(fields.millisecond),
                    ampm: value(fields.ampm),
                },
            );
        }

        input.frame.InvalidateValidity(input.node);
        if changed {
            input.frame.DispatchInputEvent(input.node);
        }
        // EditControlDidChangeValueByKeyboard (:476-480): DispatchFormControl
        // ChangeEvent, a change only when the value differs from the value
        // before the first user edit (text_control_element.cc:386-394).
        input.frame.DispatchFormControlChangeEvent(input.node);
        // DateTimeEditElement::FocusOnNextField / FocusOnPreviousField: the
        // field the key moved to takes focus.
        let field_after = owner.borrow().FocusedFieldIndex();
        if field_after != field_before {
            let pseudo = owner.borrow().FieldPseudoAt(field_after);
            if let Some((next, _)) = input
                .FieldSpans()
                .into_iter()
                .find(|(_, candidate)| Some(*candidate) == pseudo)
            {
                input.frame.FocusField(next);
            }
        }
    }
}

impl TemporalInput<'_> {
    fn Read<R>(&self, node: u64, read: impl FnOnce(&dom::Document, usize) -> R) -> Option<R> {
        let dom = self.document.borrow();
        let d = dom.GetDocument();
        Some(read(d, d.FindNodeById(node)?))
    }
    /// DateTimeEditElement::fields_: the field elements, in layout order,
    /// with their UA pseudo ids.
    fn FieldSpans(&self) -> Vec<(u64, &'static str)> {
        self.Read(self.node, |d, i| {
            d.DateTimeEditFields(i)
                .into_iter()
                .map(|(field, pseudo)| (d.Node(field).Id(), pseudo))
                .collect()
        })
        .unwrap_or_default()
    }
}
