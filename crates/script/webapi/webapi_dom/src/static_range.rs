//! StaticRange (idl/static_range.idl, static_range_init.idl): Blink
//! core/dom/static_range.cc at 6c1d401fcca5. A StaticRange keeps its
//! containers and offsets as given and never follows later mutation; its
//! native owner lives in the facade's wrapper store and its NodeRange /
//! AbstractRange members are the generated ones the live Range shares.

use std::rc::Rc;

use dom::persistent_document::DOMNodeType;
use dom::{DOMBoundaryPoint, DOMStaticRange, Document};
use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult};

use crate::idl::*;
use crate::wrappers::{DOMWrapperStore, NativeOf};

/// StaticRange (static_range.h): start_container_, start_offset_,
/// end_container_, end_offset_.
pub struct StaticRangeOwner {
    pub range: DOMStaticRange,
}

impl StaticRangeOwner {
    /// The node wrappers this range keeps alive (StaticRange::Trace:
    /// start_container_ and end_container_).
    pub fn TracedNodes(&self) -> [u64; 2] {
        [self.range.start.node_id, self.range.end.node_id]
    }
}

/// StaticRange::Create(const EphemeralRange&) (static_range.cc:20-27): the
/// StaticRange of a native range (InputEvent.getTargetRanges).
pub fn CreateStaticRange(store: &dyn DOMWrapperStore, range: DOMStaticRange) -> HostObjectRef {
    // StaticRange::Trace (static_range.cc:81-85) retains both containers.
    let range = Rc::new(StaticRangeOwner { range });
    let wrapper = store.Wrap("StaticRange", range.clone());
    store.TraceNodes(wrapper.id, &range.TracedNodes());
    wrapper
}

/// One generated StaticRange / NodeRange / AbstractRange member on wrapper
/// `receiver` (0 for the constructor).
pub struct StaticRangeBinding<'a> {
    pub document: &'a Document,
    pub store: &'a dyn DOMWrapperStore,
    pub receiver: u64,
}

impl StaticRangeBinding<'_> {
    fn Owner(&self) -> IDLResult<Rc<StaticRangeOwner>> {
        NativeOf::<StaticRangeOwner>(self.store, self.receiver)
    }
}

impl StaticRangeImpl for StaticRangeBinding<'_> {
    // cpp: static_range.cc:29-48 StaticRange::Create(StaticRangeInit).
    fn Constructor(&mut self, init: StaticRangeInit) -> IDLResult<HostObjectRef> {
        let invalid = |node: HostObjectRef| {
            self.document.FindNodeById(node.id).is_none_or(|index| {
                self.document.Node(index).Type() == DOMNodeType::kDocumentType
            })
        };
        if invalid(init.startContainer) || invalid(init.endContainer) {
            return Err(IDLException::DOM(
                "InvalidNodeTypeError",
                "Neither startContainer nor endContainer can be a DocumentType or Attribute node.",
            ));
        }
        Ok(CreateStaticRange(
            self.store,
            DOMStaticRange {
                start: DOMBoundaryPoint {
                    node_id: init.startContainer.id,
                    offset: init.startOffset as usize,
                },
                end: DOMBoundaryPoint {
                    node_id: init.endContainer.id,
                    offset: init.endOffset as usize,
                },
            },
        ))
    }
}

impl NodeRangeImpl for StaticRangeBinding<'_> {
    fn startContainer(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Owner()?.range.start.node_id,
        })
    }

    fn endContainer(&self) -> IDLResult<HostObjectRef> {
        Ok(HostObjectRef {
            id: self.Owner()?.range.end.node_id,
        })
    }
}

impl AbstractRangeImpl for StaticRangeBinding<'_> {
    fn startOffset(&self) -> IDLResult<u32> {
        Ok(self.Owner()?.range.start.offset as u32)
    }

    fn endOffset(&self) -> IDLResult<u32> {
        Ok(self.Owner()?.range.end.offset as u32)
    }

    // abstract_range.h collapsed(): same container and offset.
    fn collapsed(&self) -> IDLResult<bool> {
        Ok(self.Owner()?.range.Collapsed())
    }
}

/// Dispatch one generated StaticRange member, or a NodeRange /
/// AbstractRange member on a StaticRange wrapper.
pub fn DispatchStaticRange(
    document: &Document,
    store: &dyn DOMWrapperStore,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = StaticRangeBinding {
        document,
        store,
        receiver,
    };
    crate::idl::DispatchStaticRange(&mut binding, operation, member, arguments)
        .or_else(|| crate::idl::DispatchNodeRange(&mut binding, operation, member, arguments))
        .or_else(|| crate::idl::DispatchAbstractRange(&mut binding, operation, member, arguments))
}
