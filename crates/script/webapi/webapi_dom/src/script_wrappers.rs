//! The ScriptWrappable side of this area's natives in the Window's native
//! wrapper store (Blink platform/bindings/script_wrappable.h: one wrapper
//! per native, ScriptWrappable::Trace for the native's children).
//!
//! The facade owns the store; this area reaches it only through
//! `webapi_bindings::wrapper_store::NativeObjectStore` over Interaction's
//! `ScriptNativeObject`, so `DOMWrapperStore` and `GeometryWrappers` hold
//! for every such store.

use std::any::Any;
use std::rc::Rc;

use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::wrapper_store::NativeObjectStore;

use crate::dataset::DatasetDOMStringMap;
use crate::dom_token_list::DOMTokenListNative;
use crate::geometry::{GeometryObject, GeometryWrappers};
use crate::wrappers::DOMWrapperStore;

/// The Window's native wrapper store as this area binds it.
pub trait DOMObjectStore: NativeObjectStore<Native = dyn ScriptNativeObject> {}
impl<S: NativeObjectStore<Native = dyn ScriptNativeObject> + ?Sized> DOMObjectStore for S {}

/// The native `T` bound to wrapper `id` of `store` (V8T::ToWrappable plus a
/// type check).
pub fn NativeOfStore<T: Any>(store: &(impl DOMObjectStore + ?Sized), id: u64) -> Option<Rc<T>> {
    let object: Rc<dyn Any> = store.ScriptObject(id)?;
    object.downcast().ok()
}

/// One non-node platform object of this area bound to a wrapper (its
/// identity is the native's: ScriptWrappable <-> wrapper).
pub struct NativeDOMObject {
    pub interface: &'static str,
    pub object: Rc<dyn Any>,
}

/// The two ScriptWrappables held by ElementRareData for attributes.
/// Called only at wrapper creation and retirement, not on each read.
pub fn AttributeOwner(object: &dyn ScriptNativeObject) -> Option<u64> {
    use dom::persistent_document::attr::{Attr, NamedNodeMap};
    let native = object.AsAny().downcast_ref::<NativeDOMObject>()?;
    match native.interface {
        "Attr" => native.object.downcast_ref::<Attr>()?.OwnerElement(),
        "NamedNodeMap" => Some(native.object.downcast_ref::<NamedNodeMap>()?.element),
        _ => None,
    }
}

impl ScriptNativeObject for NativeDOMObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.object) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        self.interface
    }
    /// A ResizeObserverEntry traces its content rect and sizes.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(entry) = self
            .object
            .downcast_ref::<crate::observers::ScriptResizeObserverEntry>()
        {
            let (rect, sizes) = entry.TracedChildren();
            visit(Rc::new(NativeGeometry(GeometryObject::Rect(rect))));
            for size in sizes {
                visit(Rc::new(NativeDOMObject {
                    interface: "ResizeObserverSize",
                    object: size,
                }));
            }
        }
    }
}

/// A geometry native bound to a wrapper (one per native: its identity is
/// the native's).
pub struct NativeGeometry(pub GeometryObject);

impl ScriptNativeObject for NativeGeometry {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        self.0.Identity()
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        self.0.InterfaceName()
    }
    /// DOMRectList::Trace traces `list_`.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let GeometryObject::List(list) = &self.0 {
            for rect in &list.rects {
                visit(Rc::new(NativeGeometry(GeometryObject::Rect(rect.clone()))));
            }
        }
        // DOMQuad::Trace traces p1_ ... p4_.
        if let GeometryObject::Quad(quad) = &self.0 {
            for point in &quad.points {
                visit(Rc::new(NativeGeometry(GeometryObject::Point(point.clone()))));
            }
        }
    }
}

/// A live Range bound to a wrapper (range.h; the DOM owner keeps its
/// boundary points).
pub struct NativeRange(pub dom::DOMRangeHandle);

impl ScriptNativeObject for NativeRange {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Range"
    }
}

/// An element's DOMTokenList over one attribute.
pub struct NativeTokenList(pub Rc<DOMTokenListNative>);

impl ScriptNativeObject for NativeTokenList {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "DOMTokenList"
    }
}

/// The store's native object of an element's DOMStringMap.
pub struct DatasetObject(pub Rc<DatasetDOMStringMap>);

impl ScriptNativeObject for DatasetObject {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "DOMStringMap"
    }
}

impl<S: DOMObjectStore> DOMWrapperStore for S {
    fn Wrap(&self, interface: &'static str, object: Rc<dyn Any>) -> HostObjectRef {
        let native: Rc<dyn ScriptNativeObject> = Rc::new(NativeDOMObject { interface, object });
        HostObjectRef {
            id: NativeObjectStore::EnsureObject(self, native),
        }
    }
    fn TraceNodes(&self, owner: u64, nodes: &[u64]) {
        use javascript::javascript_runtime::HostObjectTraceChange;
        self.Publish(vec![HostObjectTraceChange::ReferenceList {
            owner,
            targets: nodes.into(),
        }]);
    }
    fn Native(&self, id: u64) -> Option<Rc<dyn Any>> {
        NativeOfStore::<NativeDOMObject>(self, id).map(|native| native.object.clone())
    }
}

impl<S: DOMObjectStore> GeometryWrappers for S {
    fn GeometryWrapper(&self, object: GeometryObject) -> HostObjectRef {
        let native: Rc<dyn ScriptNativeObject> = Rc::new(NativeGeometry(object));
        let id = NativeObjectStore::EnsureObject(self, native.clone());
        NativeObjectStore::Trace(self, native);
        HostObjectRef { id }
    }
}

/// ObserverHost::Wrap of a Window store: a NativeDOMObject wrapper; a
/// ResizeObserverEntry's children are traced.
pub fn WrapObserverObject(
    store: &(impl DOMObjectStore + ?Sized),
    interface: &'static str,
    object: Rc<dyn Any>,
) -> u64 {
    let native: Rc<dyn ScriptNativeObject> = Rc::new(NativeDOMObject { interface, object });
    let id = store.EnsureObject(native.clone());
    if interface == "ResizeObserverEntry" {
        store.Trace(native);
    }
    id
}
