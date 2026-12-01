//! The native implementations of the generated NodeList and HTMLCollection
//! (idl/node_list.idl, html_collection.idl; Blink core/dom node_list.cc,
//! core/html/html_collection.cc) over one live collection's members. The
//! collection objects and their membership caches are the facade's live
//! collection table (NodeListsNodeData's caches, `collections`); it passes
//! the members it computed for this access, in tree order.

use dom::Document;
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{DOMString, IDLOperation, IDLResult};

use crate::idl::*;

/// A NodeList / HTMLCollection receiver: its members, in collection order.
pub struct CollectionBinding<'a> {
    pub document: &'a Document,
    pub members: &'a [u64],
}

impl CollectionBinding<'_> {
    /// LiveNodeListBase / CollectionItemsCache::NodeAt: the member at
    /// `index`, `None` past the end.
    fn Item(&self, index: u32) -> Option<HostObjectRef> {
        self.members
            .get(index as usize)
            .map(|&id| HostObjectRef { id })
    }

    fn Length(&self) -> u32 {
        self.members.len() as u32
    }
}

impl NodeListImpl for CollectionBinding<'_> {
    // NodeList::item (node_list.h).
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Item(index))
    }
    // NodeList::length.
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Length())
    }
}

impl HTMLCollectionImpl for CollectionBinding<'_> {
    // HTMLCollection::length (html_collection.cc).
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Length())
    }
    // HTMLCollection::item.
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        Ok(self.Item(index))
    }
    // HTMLCollection::namedItem (html_collection.cc): the first member
    // whose id, then name, is `name`; the empty name matches nothing.
    fn namedItem(&mut self, name: DOMString) -> IDLResult<Option<HostObjectRef>> {
        let name = name.ToText();
        if name.is_empty() {
            return Ok(None);
        }
        for &id in self.members {
            let Some(index) = self.document.FindNodeById(id) else {
                continue;
            };
            let node = self.document.Node(index);
            if node.FindAttribute("id").is_some_and(|attribute| attribute.value == name)
                || node.FindAttribute("name").is_some_and(|attribute| attribute.value == name)
            {
                return Ok(Some(HostObjectRef { id }));
            }
        }
        Ok(None)
    }
}

/// Dispatch `member` of collection interface `interface` (NodeList, or
/// HTMLCollection and the interfaces inheriting its members) over
/// `members`. `None` when the interface binds no such member natively.
pub fn DispatchCollection(
    interface: &str,
    document: &Document,
    members: &[u64],
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = CollectionBinding { document, members };
    match interface {
        "NodeList" => DispatchNodeList(&mut binding, operation, member, arguments),
        "HTMLCollection" | "HTMLOptionsCollection" => {
            DispatchHTMLCollection(&mut binding, operation, member, arguments)
        }
        _ => None,
    }
}
