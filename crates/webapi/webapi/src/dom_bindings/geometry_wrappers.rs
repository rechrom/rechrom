//! The core/geometry wrappers (DOMRectReadOnly, DOMRect, DOMRectList of
//! `webapi_dom::geometry`) in the Window's native wrapper store, and the
//! routing of their generated members, constructors and static operations
//! plus Element.getClientRects / getBoundingClientRect.
use super::*;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use std::any::Any;
use webapi_dom::geometry::{self, GeometryObject};

/// A geometry native bound to a wrapper (one per native: its identity is
/// the native's).
pub(super) struct NativeGeometry(pub(super) GeometryObject);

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
    }
}

impl geometry::GeometryWrappers for window_store::WindowWrapperStore {
    fn GeometryWrapper(&self, object: GeometryObject) -> HostObjectRef {
        use webapi_fetch::wrapper_store::NativeWrapperStore;
        let native: Rc<dyn ScriptNativeObject> = Rc::new(NativeGeometry(object));
        let id = self.EnsureObject(native.clone());
        self.Trace(native);
        HostObjectRef { id }
    }
}

impl DOMJavaScriptBindings {
    fn Geometry(&self, id: HostObjectId) -> Option<Rc<NativeGeometry>> {
        self.native_store
            .NativeFromValue(&HostValue::Object(HostObjectRef { id }))
    }

    /// Whether wrapper `receiver` implements geometry interface `interface`.
    pub(super) fn GeometryImplements(&self, receiver: HostObjectId, interface: &str) -> bool {
        self.Geometry(receiver)
            .is_some_and(|native| native.0.Implements(interface))
    }

    /// Whether wrapper `receiver` is a DOMRectList (its indexed properties
    /// are intercepted).
    pub(super) fn IsGeometryList(&self, receiver: HostObjectId) -> bool {
        self.Geometry(receiver)
            .is_some_and(|native| matches!(native.0, GeometryObject::List(_)))
    }

    /// A member of the generated geometry interfaces on wrapper `receiver`:
    /// the most derived interface declaring it (DOMRect, then
    /// DOMRectReadOnly). A DOMRectList's indexed property is its item. `None`
    /// when `receiver` is not a geometry wrapper.
    pub(super) fn DispatchGeneratedGeometry(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let native = self.Geometry(receiver)?;
        let wrappers = &*self.native_store;
        if let GeometryObject::List(_) = native.0 {
            if operation == IDLOperation::Get {
                if let Some(index) = member
                    .parse::<u32>()
                    .ok()
                    .filter(|index| *index != u32::MAX && index.to_string() == member)
                {
                    let result = geometry::DispatchGeometry(
                        "DOMRectList",
                        Some(&native.0),
                        wrappers,
                        IDLOperation::Call,
                        "item",
                        &[HostValue::Number(index as f64)],
                    )?;
                    // A missing index is not a property (undefined).
                    return Some(if matches!(result.value, HostValue::Null(_)) {
                        Self::unhandled()
                    } else {
                        result
                    });
                }
            }
        }
        let interfaces: &[&str] = match &native.0 {
            GeometryObject::List(_) => &["DOMRectList"],
            GeometryObject::Rect(rect) if rect.writable => &["DOMRect", "DOMRectReadOnly"],
            GeometryObject::Rect(_) => &["DOMRectReadOnly"],
        };
        for interface in interfaces {
            if let Some(result) =
                geometry::DispatchGeometry(interface, Some(&native.0), wrappers, operation, member, arguments)
            {
                return Some(result);
            }
        }
        Some(Self::unhandled())
    }

    /// The generated geometry constructors (`__idlConstruct`) and static
    /// fromRect (`__idlStatic`). `None` for another interface.
    pub(super) fn ConstructGeometry(
        &self,
        interface: &str,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if !geometry::IsGeometryInterface(interface) {
            return None;
        }
        Some(
            geometry::DispatchGeometry(interface, None, &*self.native_store, operation, member, arguments)
                .unwrap_or_else(|| Self::type_error("Illegal constructor")),
        )
    }

    /// Element.getClientRects / getBoundingClientRect (element.cc) over
    /// the Page's geometry door: a new DOMRectList / DOMRect wrapper.
    pub(super) fn ElementGeometryCall(&mut self, receiver: HostObjectId, member: &str) -> Option<HostResult> {
        let object = match member {
            "getClientRects" => {
                geometry::ClientRects(self.services.host.read_geometry.as_mut(), receiver)
            }
            "getBoundingClientRect" => {
                geometry::BoundingClientRect(self.services.host.read_geometry.as_mut(), receiver)
            }
            _ => return None,
        };
        use webapi_dom::geometry::GeometryWrappers;
        let wrapper = self.native_store.GeometryWrapper(object);
        Some(Self::value(HostValue::Object(wrapper)))
    }
}
