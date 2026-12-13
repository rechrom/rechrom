//! HTMLElement.innerText's setter and HTMLOptionsCollection's mutators as
//! host members of the generated interfaces (moved from the facade's
//! `PrepareHTMLTextAndOptions`): each runs `html_element_text::SetInnerText`
//! or `options_collection` in the script invocation, where several DOM
//! mutations are emitted, each applied before the next is computed
//! (html_element.cc setInnerText, html_select_element.cc:246-288,
//! 565-650). The realm lends its wrapper resolution and its options
//! collection table (an options wrapper's owner select) as closures.

use std::cell::RefCell;
use std::rc::Rc;

use dom::dom_mutation::{DOMMutation, DOMMutationEmitter};
use dom::DOM;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectId, HostOperation, HostValue,
};
use webapi_bindings::host_result::type_error;
use webapi_bindings::wrapper_store::GeneratedCall;

/// The realm's lent state for these members.
pub struct TextAndOptionsRealm<'a> {
    pub document: &'a Rc<RefCell<DOM>>,
    pub emit: &'a Rc<RefCell<DOMMutationEmitter>>,
    /// The owner select of an options collection wrapper.
    pub options_root: &'a dyn Fn(HostObjectId) -> Option<HostObjectId>,
    /// The local wrapper id of an interface-typed value.
    pub local: &'a dyn Fn(&HostValue) -> Option<HostObjectId>,
    /// Whether a wrapper implements HTMLElement (the setter's brand check).
    pub is_html_element: &'a dyn Fn(HostObjectId) -> bool,
    /// The realm's DOMException value of (name, message), thrown by the
    /// outerText setter.
    pub dom_exception: &'a dyn Fn(&str, &str) -> HostValue,
}

/// The continuation of an innerText setter or an HTMLOptionsCollection
/// mutator (length setter, add, remove, the indexed setter reached through
/// the exotic wrapper's host property write). `None` for any other call.
pub fn PrepareTextAndOptionsMember(
    realm: &TextAndOptionsRealm<'_>,
    call: &HostCall<'_>,
) -> Option<HostContinuation> {
    let text = |value: &HostValue| -> Vec<u16> {
        match value {
            HostValue::String(text) => text.encode_utf16().collect(),
            HostValue::String16(units) => units.to_vec(),
            _ => Vec::new(),
        }
    };
    let document = realm.document.clone();
    let emit = realm.emit.clone();
    // The indexed setter of an options collection wrapper (a host
    // property write; AnonymousIndexedSetter).
    if call.operation == HostOperation::kSet {
        let select = (realm.options_root)(call.receiver)?;
        let option = call.arguments.first().cloned().unwrap_or_default();
        // The length setter reached through the exotic wrapper's host
        // property write ([CEReactions] unsigned long conversion).
        if call.member == "length" {
            let length = match &option {
                HostValue::Number(length) if length.is_finite() => (*length as i64 as u32) as usize,
                _ => 0,
            };
            return Some(Box::new(move |_| {
                crate::options_collection::SetLength(&document, select, length, &mut |m| {
                    (emit.borrow_mut())(m)
                })
            }));
        }
        let index = call.member.parse::<u32>().ok().filter(|index| index.to_string() == call.member)?;
        return Some(Box::new(move |_| {
            crate::options_collection::SetOption(&document, select, index as usize, &option, &mut |m| {
                (emit.borrow_mut())(m)
            })
        }));
    }
    match GeneratedCall::Read(call)? {
        GeneratedCall::Setter {
            receiver,
            interface: "HTMLElement",
            member: "innerText",
            value,
        } => {
            let id = (realm.local)(receiver)?;
            if !(realm.is_html_element)(id) {
                return Some(Box::new(|_| type_error("Illegal invocation")));
            }
            let units = text(value);
            Some(Box::new(move |_| {
                crate::html_element_text::SetInnerText(&document, id, &units, &mut |m| {
                    (emit.borrow_mut())(m)
                })
            }))
        }
        // HTMLElement::setOuterText (html_element.cc:1055-1089): its
        // DOMException is thrown before any mutation.
        GeneratedCall::Setter {
            receiver,
            interface: "HTMLElement",
            member: "outerText",
            value,
        } => {
            let id = (realm.local)(receiver)?;
            if !(realm.is_html_element)(id) {
                return Some(Box::new(|_| type_error("Illegal invocation")));
            }
            if let Some((name, message)) = crate::html_element_text::OuterTextException(&document, id) {
                let thrown = (realm.dom_exception)(name, message);
                return Some(Box::new(move |_| javascript::javascript_runtime::HostResult {
                    thrown: Some(thrown),
                    ..Default::default()
                }));
            }
            let units = text(value);
            Some(Box::new(move |_| {
                crate::html_element_text::SetOuterText(&document, id, &units, &mut |m| {
                    (emit.borrow_mut())(m)
                })
            }))
        }
        GeneratedCall::Setter {
            receiver,
            interface: "HTMLOptionsCollection",
            member: "length",
            value,
        } => {
            let select = (realm.options_root)((realm.local)(receiver)?)?;
            let length = match value {
                HostValue::Number(length) => *length as usize,
                _ => 0,
            };
            Some(Box::new(move |_| {
                crate::options_collection::SetLength(&document, select, length, &mut |m| {
                    (emit.borrow_mut())(m)
                })
            }))
        }
        // HTMLSelectElement::setLength (html_select_element.cc), the same
        // algorithm as HTMLOptionsCollection's length setter.
        GeneratedCall::Setter {
            receiver,
            interface: "HTMLSelectElement",
            member: "length",
            value,
        } => {
            let select = (realm.local)(receiver)?;
            let length = match value {
                HostValue::Number(length) => *length as usize,
                _ => 0,
            };
            Some(Box::new(move |_| {
                crate::options_collection::SetLength(&document, select, length, &mut |m| {
                    (emit.borrow_mut())(m)
                })
            }))
        }
        GeneratedCall::Operation {
            receiver,
            member: member @ ("add" | "remove"),
            arguments,
        } => {
            let id = (realm.local)(receiver)?;
            // HTMLOptionsCollection::add / remove forward to the owner
            // select (html_options_collection.cc:73-109); HTMLSelectElement
            // ::add / remove (html_select_element.cc:246-288) are the same
            // operations on the select itself. Its remove is overloaded
            // (html_select_element.idl:51-52): the generated wire carries
            // the selected overload first; overload 0 is ChildNode::remove.
            let (select, arguments) = match (realm.options_root)(id) {
                Some(select) => (select, arguments.to_vec()),
                None if crate::options_collection::IsSelect(&document, id) => {
                    if member == "remove" {
                        let overload = match arguments.first() {
                            Some(HostValue::Number(overload)) => *overload,
                            _ => 0.0,
                        };
                        if overload == 0.0 {
                            return Some(Box::new(move |_| {
                                crate::options_collection::RemoveSelf(&document, id, &mut |m| {
                                    (emit.borrow_mut())(m)
                                })
                            }));
                        }
                        (id, arguments.get(1..).unwrap_or(&[]).to_vec())
                    } else {
                        (id, arguments.to_vec())
                    }
                }
                None => return None,
            };
            let member = member.to_owned();
            Some(Box::new(move |_| {
                let mut emit = |m: &DOMMutation| (emit.borrow_mut())(m);
                if member == "add" {
                    let element = arguments.first().cloned().unwrap_or_default();
                    let before = arguments.get(1).cloned().unwrap_or_default();
                    crate::options_collection::Add(&document, select, &element, &before, &mut emit)
                } else {
                    let index = match arguments.first() {
                        Some(HostValue::Number(index)) => *index,
                        _ => -1.0,
                    };
                    crate::options_collection::Remove(&document, select, index, &mut emit)
                }
            }))
        }
        _ => None,
    }
}
