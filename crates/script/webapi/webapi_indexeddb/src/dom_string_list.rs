//! DOMStringList (core/dom/dom_string_list.{h,cc} at 6c1d401f): the
//! object store and index name lists IndexedDB returns.

use interaction::script::ScriptNativeObject;
use std::any::Any;
use std::rc::Rc;

/// DOMStringList: a fixed, sorted list of strings.
pub struct DOMStringList {
    strings: Vec<Vec<u16>>,
}

impl DOMStringList {
    pub fn new(strings: Vec<Vec<u16>>) -> Rc<Self> {
        Rc::new(Self { strings })
    }
    pub fn length(&self) -> u32 {
        self.strings.len() as u32
    }
    /// DOMStringList::item: null past the end.
    pub fn item(&self, index: u32) -> Option<&[u16]> {
        self.strings.get(index as usize).map(Vec::as_slice)
    }
    /// DOMStringList::contains.
    pub fn contains(&self, string: &[u16]) -> bool {
        self.strings.iter().any(|item| item.as_slice() == string)
    }
}

impl ScriptNativeObject for DOMStringList {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "DOMStringList"
    }
}
