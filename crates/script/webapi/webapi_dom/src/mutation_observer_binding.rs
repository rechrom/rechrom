//! MutationObserver and MutationRecord (idl/mutation_observer.idl,
//! mutation_observer_init.idl, mutation_record.idl) over the existing
//! `mutation_observers::DOMNativeMutationObservers` owner: Blink core/dom
//! mutation_observer.cc and mutation_record.cc at 6c1d401fcca5.
//!
//! The observer's native owner (`ScriptMutationObserver`: id and callback)
//! and each record's (`MutationRecordOwner`) live in the facade's wrapper
//! store. Registration, record capture, the notify microtask and delivery
//! stay with the DOM-side owner; delivery calls the callback natively
//! (`DOMNativeMutationObservers::DeliverScriptObserver`).

use std::collections::HashSet;
use std::rc::Rc;

use dom::mutation_observers::{CapturedMutationData, MutationObserverOptions};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue, JavaScriptFunction};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

use crate::idl::*;
use crate::mutation_observers::{
    DOMNativeMutationObservers, MutationRecordOwner, ScriptMutationObserver,
};
use crate::wrappers::{DOMWrapperStore, NativeOf};

/// The facade's static NodeList of a record's added / removed nodes
/// (MutationRecord's [SameObject] StaticNodeList).
pub type StaticNodeListFactory<'a> = &'a dyn Fn(Vec<u64>) -> HostObjectRef;

/// One generated MutationObserver member on wrapper `receiver` (0 for the
/// constructor).
pub struct MutationObserverBinding<'a> {
    pub observers: &'a Rc<DOMNativeMutationObservers>,
    pub store: &'a dyn DOMWrapperStore,
    pub receiver: u64,
}

impl MutationObserverBinding<'_> {
    fn Observer(&self) -> IDLResult<Rc<ScriptMutationObserver>> {
        NativeOf::<ScriptMutationObserver>(self.store, self.receiver)
    }
}

impl MutationObserverImpl for MutationObserverBinding<'_> {
    // cpp: mutation_observer.cc:185-194 MutationObserver::Create.
    fn Constructor(&mut self, callback: JavaScriptFunction) -> IDLResult<HostObjectRef> {
        let observer = self.observers.CreateScriptObserver(callback);
        let wrapper = self.store.Wrap("MutationObserver", observer.clone());
        observer.wrapper.set(wrapper.id);
        Ok(wrapper)
    }

    // cpp: mutation_observer.cc:204-275 MutationObserver::observe.
    fn observe(&mut self, target: HostObjectRef, options: MutationObserverInit) -> IDLResult<()> {
        let observer = self.Observer()?;
        let attribute_old_value_set = options.attributeOldValue.unwrap_or(false);
        let attribute_filter = options.attributeFilter.as_ref().map(|names| {
            names.iter().map(DOMString::ToText).collect::<HashSet<String>>()
        });
        let attributes = options.attributes.unwrap_or(false)
            || (options.attributes.is_none()
                && (options.attributeOldValue.is_some() || options.attributeFilter.is_some()));
        let character_data_old_value_set = options.characterDataOldValue.unwrap_or(false);
        let character_data = options.characterData.unwrap_or(false)
            || (options.characterData.is_none() && options.characterDataOldValue.is_some());
        let child_list = options.childList;
        let subtree = options.subtree;

        if !attributes {
            if attribute_old_value_set {
                return Err(IDLException::TypeError(
                    "The options object may only set 'attributeOldValue' to true when 'attributes' is true or not present.".into(),
                ));
            }
            if attribute_filter.is_some() {
                return Err(IDLException::TypeError(
                    "The options object may only set 'attributeFilter' when 'attributes' is true or not present.".into(),
                ));
            }
        }
        if !character_data && character_data_old_value_set {
            return Err(IDLException::TypeError(
                "The options object may only set 'characterDataOldValue' to true when 'characterData' is true or not present.".into(),
            ));
        }
        if !(attributes || character_data || child_list) {
            return Err(IDLException::TypeError(
                "The options object must set at least one of 'attributes', 'characterData', or 'childList' to true.".into(),
            ));
        }
        // node->RegisterMutationObserver(*this, options, attribute_filter).
        let registered = self.observers.Observe(
            observer.id,
            target.id,
            MutationObserverOptions {
                child_list,
                attributes,
                character_data,
                subtree,
                attribute_old_value: attribute_old_value_set,
                character_data_old_value: character_data_old_value_set,
                attribute_filter,
            },
        );
        if registered {
            Ok(())
        } else {
            Err(IDLException::TypeError(
                "parameter 1 is not of type 'Node'.".into(),
            ))
        }
    }

    // cpp: mutation_observer.cc:284-297 MutationObserver::disconnect.
    fn disconnect(&mut self) -> IDLResult<()> {
        let observer = self.Observer()?;
        self.observers.Disconnect(observer.id);
        Ok(())
    }

    // cpp: mutation_observer.cc:277-282 MutationObserver::takeRecords.
    fn takeRecords(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let observer = self.Observer()?;
        Ok(self
            .observers
            .TakeRecordOwners(observer.id)
            .into_iter()
            .map(|record| self.store.Wrap("MutationRecord", Rc::new(record)))
            .collect())
    }
}

/// One generated MutationRecord member on wrapper `receiver`.
pub struct MutationRecordBinding<'a> {
    pub record: Rc<MutationRecordOwner>,
    pub static_node_list: StaticNodeListFactory<'a>,
}

impl MutationRecordBinding<'_> {
    /// The record's [SameObject] NodeList (mutation_record.cc
    /// RecordWithEmptyNodeLists / ChildListRecord): created once per record.
    fn NodeList(&self, removed: bool) -> HostObjectRef {
        let cell = if removed {
            &self.record.removed_nodes
        } else {
            &self.record.added_nodes
        };
        if let Some(list) = cell.get() {
            return list;
        }
        let nodes = match self.record.data.as_ref() {
            CapturedMutationData::ChildList {
                added_nodes,
                removed_nodes,
                ..
            } => {
                if removed {
                    removed_nodes.clone()
                } else {
                    added_nodes.clone()
                }
            }
            _ => Vec::new(),
        };
        let list = (self.static_node_list)(nodes);
        cell.set(Some(list));
        list
    }

    fn OldValue(&self, value: &Option<Rc<[u16]>>) -> Option<DOMString> {
        if !self.record.old_value {
            return None;
        }
        value.clone().map(DOMString::Units)
    }
}

impl MutationRecordImpl for MutationRecordBinding<'_> {
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            match self.record.data.as_ref() {
                CapturedMutationData::Attributes { .. } => "attributes",
                CapturedMutationData::CharacterData { .. } => "characterData",
                CapturedMutationData::ChildList { .. } => "childList",
            }
            .into(),
        ))
    }

    fn target(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.record.target,
        })
    }

    fn addedNodes(&self) -> IDLResult<HostObjectRef> {
        Ok(self.NodeList(false))
    }

    fn removedNodes(&self) -> IDLResult<HostObjectRef> {
        Ok(self.NodeList(true))
    }

    fn previousSibling(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(match self.record.data.as_ref() {
            CapturedMutationData::ChildList {
                previous_sibling, ..
            } => previous_sibling.map(|id| HostObjectRef { id }),
            _ => None,
        })
    }

    fn nextSibling(&self) -> IDLResult<Option<HostObjectRef>> {
        Ok(match self.record.data.as_ref() {
            CapturedMutationData::ChildList { next_sibling, .. } => {
                next_sibling.map(|id| HostObjectRef { id })
            }
            _ => None,
        })
    }

    fn attributeName(&self) -> IDLResult<Option<DOMString>> {
        Ok(match self.record.data.as_ref() {
            CapturedMutationData::Attributes { name, .. } => Some(DOMString::Text(name.clone())),
            _ => None,
        })
    }

    fn attributeNamespace(&self) -> IDLResult<Option<DOMString>> {
        Ok(match self.record.data.as_ref() {
            CapturedMutationData::Attributes { namespace, .. } if !namespace.is_empty() => {
                Some(DOMString::Text(namespace.clone()))
            }
            _ => None,
        })
    }

    fn oldValue(&self) -> IDLResult<Option<DOMString>> {
        Ok(match self.record.data.as_ref() {
            CapturedMutationData::Attributes { old_value, .. } => self.OldValue(old_value),
            CapturedMutationData::CharacterData { old_value } => old_value.as_deref()
                .filter(|_| self.record.old_value)
                .map(|units| DOMString::Units(Rc::from(units))),
            CapturedMutationData::ChildList { .. } => None,
        })
    }
}

/// Whether `interface` is MutationObserver or MutationRecord.
pub fn IsMutationObserver(interface: &str) -> bool {
    matches!(interface, "MutationObserver" | "MutationRecord")
}

/// Dispatch one generated MutationObserver / MutationRecord member on
/// wrapper `receiver` (0 for the constructor).
#[allow(clippy::too_many_arguments)]
pub fn DispatchMutationObserver(
    observers: &Rc<DOMNativeMutationObservers>,
    store: &dyn DOMWrapperStore,
    static_node_list: StaticNodeListFactory<'_>,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    match interface {
        "MutationObserver" => {
            let mut binding = MutationObserverBinding {
                observers,
                store,
                receiver,
            };
            DispatchMutationObserver_(&mut binding, operation, member, arguments)
        }
        "MutationRecord" => {
            let record = match NativeOf::<MutationRecordOwner>(store, receiver) {
                Ok(record) => record,
                Err(error) => return Some(error.IntoHostResult()),
            };
            let mut binding = MutationRecordBinding {
                record,
                static_node_list,
            };
            DispatchMutationRecord(&mut binding, operation, member, arguments)
        }
        _ => None,
    }
}

#[allow(non_snake_case)]
fn DispatchMutationObserver_(
    binding: &mut MutationObserverBinding<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchMutationObserver(binding, operation, member, arguments)
}
