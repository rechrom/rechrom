//! Blink core/html/forms/radio_node_list.cc:54-91. The DOM supplies live
//! membership and radio-group state. A value write uses the same checked
//! mutation as HTMLInputElement::setChecked.
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::persistent_document::DOMInputType;
use dom::Document;
use std::rc::Rc;

fn radio(document: &Document, id: u64) -> Option<(usize, Rc<[u16]>)> {
    let index = document.FindNodeById(id)?;
    if document.InputType(index) != Some(DOMInputType::kRadio) {
        return None;
    }
    let value = document.ControlValueUTF16(index);
    (!value.is_empty()).then_some((index, value))
}

pub fn Value(document: &Document, ids: &[u64]) -> Rc<[u16]> {
    ids.iter()
        .find_map(|&id| {
            let (index, value) = radio(document, id)?;
            document.ControlChecked(index).then_some(value)
        })
        .unwrap_or_default()
}

pub fn SetValue(document: &Document, ids: &[u64], value: &[u16]) -> Option<DOMMutation> {
    ids.iter().find_map(|&id| {
        let (_, current) = radio(document, id)?;
        (current.as_ref() == value).then(|| DOMMutation {
            mutation_type: DOMMutationType::kSetControlChecked,
            target_node_id: id,
            bool_value: true,
            ..Default::default()
        })
    })
}
