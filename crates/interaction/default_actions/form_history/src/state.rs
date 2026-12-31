//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/forms/form_controller.{h,cc}.
use crate::controller::FormStateDocument;
use std::{
    collections::{HashMap, VecDeque},
    rc::Rc,
};
pub type StateString = Rc<[u16]>;
pub type StateVector = Vec<StateString>;
pub(super) fn text(value: &str) -> StateString {
    value.encode_utf16().collect::<Vec<_>>().into()
}
pub(super) fn signature() -> StateString {
    text("\n\r?% Blink serialized form state version 10 \n\r=&")
}
fn number(value: usize) -> StateString {
    text(&value.to_string())
}
fn uint(value: &[u16]) -> usize {
    foundation::number_conversion::string_to_number::StringToUintLoose(value).unwrap_or(0) as usize
}
fn valid_custom_element_name(name: &[u16]) -> bool {
    let Ok(name) = String::from_utf16(name) else {
        return false;
    };
    name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name.contains('-')
        && !name.bytes().any(|c| {
            c.is_ascii_uppercase()
                || matches!(c, 0 | b'\t' | b'\n' | b'\x0c' | b'\r' | b' ' | b'/' | b'>')
        })
        && !matches!(
            name.as_str(),
            "annotation-xml"
                | "color-profile"
                | "font-face"
                | "font-face-src"
                | "font-face-uri"
                | "font-face-format"
                | "font-face-name"
                | "missing-glyph"
        )
}
#[derive(Default)]
pub(super) struct FormKeyGenerator {
    forms: HashMap<u64, StateString>,
    indices: HashMap<StateString, usize>,
}
impl FormKeyGenerator {
    pub(super) fn Forget(&mut self, form: u64) {
        self.forms.remove(&form);
    }
    pub(super) fn FormKey(
        &mut self,
        document: &dyn FormStateDocument,
        control: u64,
    ) -> StateString {
        let Some(form) = document.OwnerFormForState(control) else {
            return text("No owner");
        };
        if let Some(key) = self.forms.get(&form) {
            return key.clone();
        }
        let signature = document.FormSignature(form);
        let index = self.indices.entry(signature.clone()).or_default();
        let mut key = signature.to_vec();
        key.extend(" #".encode_utf16());
        key.extend(index.to_string().encode_utf16());
        *index += 1;
        let key: StateString = key.into();
        self.forms.insert(form, key.clone());
        key
    }
}
#[derive(Default)]
pub(super) struct SavedFormState {
    states: HashMap<(StateString, StateString), VecDeque<StateVector>>,
    count: usize,
}
impl SavedFormState {
    pub(super) fn Append(&mut self, name: StateString, kind: StateString, state: StateVector) {
        self.states
            .entry((name, kind))
            .or_default()
            .push_back(state);
        self.count += 1;
    }
    pub(super) fn IsEmpty(&self) -> bool {
        self.count == 0
    }
    pub(super) fn Retry(&mut self, name: StateString, kind: StateString, state: StateVector) {
        self.states
            .entry((name, kind))
            .or_default()
            .push_front(state);
        self.count += 1;
    }
    pub(super) fn Take(&mut self, name: StateString, kind: StateString) -> StateVector {
        let key = (name, kind);
        let Some(queue) = self.states.get_mut(&key) else {
            return Vec::new();
        };
        let state = queue.pop_front().expect("nonempty source state queue");
        self.count -= 1;
        if queue.is_empty() {
            self.states.remove(&key);
        }
        state
    }
    pub(super) fn SerializeTo(self, output: &mut StateVector) {
        output.push(number(self.count));
        for ((name, kind), queue) in self.states {
            for state in queue {
                output.push(name.clone());
                output.push(kind.clone());
                output.push(number(state.len()));
                output.extend(state);
            }
        }
    }
    fn Deserialize(input: &[StateString], index: &mut usize) -> Option<Self> {
        let count = uint(input.get(*index)?);
        *index += 1;
        if count == 0 {
            return None;
        }
        let mut result = Self::default();
        for _ in 0..count {
            let name = input.get(*index)?.clone();
            let kind = input.get(index.checked_add(1)?)?.clone();
            *index += 2;
            if kind.is_empty() || kind.iter().any(|&c| c != 45 && !(97..=122).contains(&c)) {
                // Native controls have ASCII type names. Custom element names
                // are validated by the same source CustomElement name parser.
                if !valid_custom_element_name(&kind) {
                    return None;
                }
            }
            let size = uint(input.get(*index)?);
            *index += 1;
            let end = index.checked_add(size)?;
            let state = input.get(*index..end)?.to_vec();
            *index = end;
            result.Append(name, kind, state);
        }
        Some(result)
    }
}
pub(super) fn deserialize(input: &[StateString]) -> HashMap<StateString, SavedFormState> {
    let mut result = HashMap::new();
    if input.first() != Some(&signature()) {
        return result;
    }
    let mut index = 1;
    while index + 1 < input.len() {
        let key = input[index].clone();
        index += 1;
        let Some(state) = SavedFormState::Deserialize(input, &mut index) else {
            return HashMap::new();
        };
        result.entry(key).or_insert(state);
    }
    if index != input.len() {
        result.clear();
    }
    result
}
pub fn GetReferencedFilePaths(input: &[StateString]) -> StateVector {
    let mut paths = Vec::new();
    for form in deserialize(input).into_values() {
        for ((_, kind), queue) in form.states {
            if kind.as_ref() == [102, 105, 108, 101] {
                for state in queue {
                    paths.extend(crate::files::FilesFromFormControlState(&state));
                }
            }
        }
    }
    paths
}
