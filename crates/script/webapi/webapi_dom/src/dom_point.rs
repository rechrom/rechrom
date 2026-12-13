//! core/geometry's DOMPointReadOnly and DOMPoint (idl/dom_point*.idl;
//! Chromium third_party/blink/renderer/core/geometry/dom_point_read_only.cc
//! and dom_point.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) behind
//! their generated `<Name>Impl` traits: wrapper objects of the Window's
//! store (`geometry::GeometryObject::Point`). DOMMatrixReadOnly's
//! transformPoint creates them.

use std::cell::Cell;
use std::rc::Rc;

use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult};

use crate::geometry::{GeometryObject, GeometryWrappers};
use crate::idl::{DOMMatrixInit, DOMPointImpl, DOMPointInit, DOMPointReadOnlyImpl};

/// A DOMPointReadOnly or DOMPoint (dom_point_read_only.h `x_`, `y_`, `z_`,
/// `w_`); `writable` selects DOMPoint.
pub struct DOMPointNative {
    pub x: Cell<f64>,
    pub y: Cell<f64>,
    pub z: Cell<f64>,
    pub w: Cell<f64>,
    pub writable: bool,
}

impl DOMPointNative {
    /// DOMPointReadOnly(x, y, z, w) (dom_point_read_only.cc:63-64).
    pub fn new(x: f64, y: f64, z: f64, w: f64, writable: bool) -> Self {
        Self {
            x: Cell::new(x),
            y: Cell::new(y),
            z: Cell::new(z),
            w: Cell::new(w),
            writable,
        }
    }
}

/// The receiver of one generated DOMPointReadOnly / DOMPoint member: the
/// native (`None` for a constructor or static operation) and the store.
pub struct DOMPointBinding<'a> {
    pub point: Option<Rc<DOMPointNative>>,
    pub wrappers: &'a dyn GeometryWrappers,
}

impl DOMPointBinding<'_> {
    fn Point(&self) -> IDLResult<&Rc<DOMPointNative>> {
        self.point
            .as_ref()
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Create(&self, x: f64, y: f64, z: f64, w: f64, writable: bool) -> HostObjectRef {
        self.wrappers
            .GeometryWrapper(GeometryObject::Point(Rc::new(DOMPointNative::new(x, y, z, w, writable))))
    }
    fn Get(&self, field: fn(&DOMPointNative) -> &Cell<f64>) -> IDLResult<f64> {
        Ok(field(self.Point()?).get())
    }
    fn Set(&self, field: fn(&DOMPointNative) -> &Cell<f64>, value: f64) -> IDLResult<()> {
        field(self.Point()?).set(value);
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/geometry/dom_point_read_only.cc
impl DOMPointReadOnlyImpl for DOMPointBinding<'_> {
    fn Constructor(&mut self, x: f64, y: f64, z: f64, w: f64) -> IDLResult<HostObjectRef> {
        Ok(self.Create(x, y, z, w, false))
    }
    /// dom_point_read_only.cc:29-32 FromPoint.
    fn fromPoint(&mut self, other: DOMPointInit) -> IDLResult<HostObjectRef> {
        Ok(self.Create(other.x, other.y, other.z, other.w, false))
    }
    fn x(&self) -> IDLResult<f64> {
        self.Get(|p| &p.x)
    }
    fn y(&self) -> IDLResult<f64> {
        self.Get(|p| &p.y)
    }
    fn z(&self) -> IDLResult<f64> {
        self.Get(|p| &p.z)
    }
    fn w(&self) -> IDLResult<f64> {
        self.Get(|p| &p.w)
    }
    /// dom_point_read_only.cc:34-61 matrixTransform: the point through
    /// DOMMatrixReadOnly::fromMatrix(matrix), a new DOMPoint (the same
    /// arithmetic as DOMMatrixReadOnly::transformPoint).
    fn matrixTransform(&mut self, matrix: DOMMatrixInit) -> IDLResult<HostObjectRef> {
        let matrix = crate::dom_matrix::FromMatrixInit(matrix, false)?;
        let point = self.Point()?;
        let transformed = matrix.TransformPoint(point.x.get(), point.y.get(), point.z.get(), point.w.get());
        Ok(self
            .wrappers
            .GeometryWrapper(GeometryObject::Point(Rc::new(transformed))))
    }
    /// dom_point_read_only.cc:20-27 toJSONForBinding.
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let point = self.Point()?;
        Ok(HostValue::Record(vec![
            ("x".into(), HostValue::Number(point.x.get())),
            ("y".into(), HostValue::Number(point.y.get())),
            ("z".into(), HostValue::Number(point.z.get())),
            ("w".into(), HostValue::Number(point.w.get())),
        ]))
    }
}

// cpp: third_party/blink/renderer/core/geometry/dom_point.cc
impl DOMPointImpl for DOMPointBinding<'_> {
    fn Constructor(&mut self, x: f64, y: f64, z: f64, w: f64) -> IDLResult<HostObjectRef> {
        Ok(self.Create(x, y, z, w, true))
    }
    /// dom_point.cc:15-18 fromPoint.
    fn fromPoint(&mut self, other: DOMPointInit) -> IDLResult<HostObjectRef> {
        Ok(self.Create(other.x, other.y, other.z, other.w, true))
    }
    fn x(&self) -> IDLResult<f64> {
        self.Get(|p| &p.x)
    }
    fn y(&self) -> IDLResult<f64> {
        self.Get(|p| &p.y)
    }
    fn z(&self) -> IDLResult<f64> {
        self.Get(|p| &p.z)
    }
    fn w(&self) -> IDLResult<f64> {
        self.Get(|p| &p.w)
    }
    fn setX(&mut self, value: f64) -> IDLResult<()> {
        self.Set(|p| &p.x, value)
    }
    fn setY(&mut self, value: f64) -> IDLResult<()> {
        self.Set(|p| &p.y, value)
    }
    fn setZ(&mut self, value: f64) -> IDLResult<()> {
        self.Set(|p| &p.z, value)
    }
    fn setW(&mut self, value: f64) -> IDLResult<()> {
        self.Set(|p| &p.w, value)
    }
}

/// Dispatch `member` of DOMPointReadOnly or DOMPoint (`interface`) on
/// `point` (`None` for a constructor or static operation).
pub fn DispatchDOMPointFamily(
    interface: &str,
    point: Option<Rc<DOMPointNative>>,
    wrappers: &dyn GeometryWrappers,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl::{DispatchDOMPoint, DispatchDOMPointReadOnly};
    let mut binding = DOMPointBinding { point, wrappers };
    if interface == "DOMPoint" {
        DispatchDOMPoint(&mut binding, operation, member, arguments)
    } else {
        DispatchDOMPointReadOnly(&mut binding, operation, member, arguments)
    }
}
