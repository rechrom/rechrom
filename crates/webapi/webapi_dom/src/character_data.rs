//! CharacterData (Blink core/dom/character_data.cc) behind the generated
//! `CharacterDataImpl` (idl/character_data.idl).
//!
//! The binding reads the live document under the facade's read borrow. A
//! setter records the one `DOMMutation` it needs; `bindings::Dispatch`
//! returns it as a `DOMOperation` the facade applies after releasing its
//! borrow (`operations::Run`).

use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom::Document;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::idl::CharacterDataImpl;

pub struct CharacterDataBinding<'a> {
    document: &'a Document,
    index: usize,
    receiver: u64,
    /// The mutation a setter or method asked for.
    pub(crate) mutation: Option<DOMMutation>,
}

impl<'a> CharacterDataBinding<'a> {
    /// `index` must be a CharacterData node (Text, Comment, CDATASection,
    /// ProcessingInstruction).
    pub fn new(document: &'a Document, index: usize, receiver: u64) -> Self {
        debug_assert!(crate::node::IsCharacterData(document.Node(index).Type()));
        Self {
            document,
            index,
            receiver,
            mutation: None,
        }
    }

    fn Data(&self) -> &str {
        self.document.Node(self.index).Data()
    }
}

impl CharacterDataImpl for CharacterDataBinding<'_> {
    // character_data.h data()
    fn data(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Data().into()))
    }

    // cpp: third_party/blink/renderer/core/dom/character_data.cc:54-60
    // CharacterData::setData. The DOM engine's kSetTextContent on a
    // CharacterData node runs SetDataAndUpdate (replace 0..old length).
    fn setData(&mut self, value: DOMString) -> IDLResult<()> {
        self.mutation = Some(DOMMutation {
            mutation_type: DOMMutationType::kSetTextContent,
            target_node_id: self.receiver,
            value: value.ToText(),
            utf16_value: value.Units(),
            ..Default::default()
        });
        Ok(())
    }

    // character_data.h length(): data_.length() in UTF-16 code units.
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Data().encode_utf16().count() as u32)
    }

    // cpp: third_party/blink/renderer/core/dom/character_data.cc:62-75
    fn substringData(&mut self, offset: u32, count: u32) -> IDLResult<DOMString> {
        let units: Vec<u16> = self.Data().encode_utf16().collect();
        let length = units.len();
        let offset = offset as usize;
        if offset > length {
            return Err(IDLException::DOM(
                "IndexSizeError",
                format!("The offset {offset} is greater than the node's length ({length})."),
            ));
        }
        let end = offset + (count as usize).min(length - offset);
        Ok(DOMString::FromUnits(&units[offset..end]))
    }

    // appendData / insertData / deleteData / replaceData go through
    // CharacterData::SetDataAndUpdate with a partial TextDiffRange, which
    // updates live Range boundaries by offset (character_data.cc:77-180).
    // The DOM engine has no partial-replace mutation yet, so these are not
    // bound (the bootstrap installs none of them).
    fn appendData(&mut self, _data: DOMString) -> IDLResult<()> {
        Err(IDLException::NotImplemented)
    }
    fn insertData(&mut self, _offset: u32, _data: DOMString) -> IDLResult<()> {
        Err(IDLException::NotImplemented)
    }
    fn deleteData(&mut self, _offset: u32, _count: u32) -> IDLResult<()> {
        Err(IDLException::NotImplemented)
    }
    fn replaceData(&mut self, _offset: u32, _count: u32, _data: DOMString) -> IDLResult<()> {
        Err(IDLException::NotImplemented)
    }
}
