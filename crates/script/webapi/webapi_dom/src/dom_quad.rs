//! core/geometry's DOMQuad (idl/dom_quad.idl; Chromium
//! third_party/blink/renderer/core/geometry/dom_quad.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) behind its generated
//! `DOMQuadImpl`: a wrapper object of the Window's store
//! (`geometry::GeometryObject::Quad`) holding its four DOMPoints, each a
//! [SameObject] DOMPoint wrapper of the same store. Blink's DOMQuadPoint
//! only marks the quad's cached bounds dirty on a write; getBounds here
//! computes them from the points on every call, which is the same value.

use std::rc::Rc;

use javascript::javascript_runtime::{HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult};

use crate::dom_point::DOMPointNative;
use crate::geometry::{DOMRectNative, GeometryObject, GeometryWrappers, NanSafeMax, NanSafeMin};
use crate::idl::{DOMPointInit, DOMQuadImpl, DOMRectInit};

/// A DOMQuad (dom_quad.h `p1_` ... `p4_`, DOMQuadPoints: writable DOMPoints).
pub struct DOMQuadNative {
    pub points: [Rc<DOMPointNative>; 4],
}

impl DOMQuadNative {
    fn FromPoints(points: [(f64, f64, f64, f64); 4]) -> Self {
        Self {
            points: points.map(|(x, y, z, w)| Rc::new(DOMPointNative::new(x, y, z, w, true))),
        }
    }
    /// DOMQuad(x, y, width, height) (dom_quad.cc): the rect's corners
    /// clockwise from its origin, z 0, w 1.
    fn FromRect(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self::FromPoints([
            (x, y, 0.0, 1.0),
            (x + width, y, 0.0, 1.0),
            (x + width, y + height, 0.0, 1.0),
            (x, y + height, 0.0, 1.0),
        ])
    }
}

fn NanSafeMin4(a: f64, b: f64, c: f64, d: f64) -> f64 {
    NanSafeMin(NanSafeMin(a, b), NanSafeMin(c, d))
}
fn NanSafeMax4(a: f64, b: f64, c: f64, d: f64) -> f64 {
    NanSafeMax(NanSafeMax(a, b), NanSafeMax(c, d))
}

/// The receiver of one generated DOMQuad member: the native (`None` for the
/// constructor or a static operation) and the store.
pub struct DOMQuadBinding<'a> {
    pub quad: Option<Rc<DOMQuadNative>>,
    pub wrappers: &'a dyn GeometryWrappers,
}

impl DOMQuadBinding<'_> {
    fn Quad(&self) -> IDLResult<&Rc<DOMQuadNative>> {
        self.quad
            .as_ref()
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Create(&self, quad: DOMQuadNative) -> HostObjectRef {
        self.wrappers.GeometryWrapper(GeometryObject::Quad(Rc::new(quad)))
    }
    /// The [SameObject] DOMPoint wrapper of point `index`.
    fn Point(&self, index: usize) -> IDLResult<HostObjectRef> {
        let point = self.Quad()?.points[index].clone();
        Ok(self.wrappers.GeometryWrapper(GeometryObject::Point(point)))
    }
}

// cpp: third_party/blink/renderer/core/geometry/dom_quad.cc
impl DOMQuadImpl for DOMQuadBinding<'_> {
    /// DOMQuad::Create(p1, p2, p3, p4): DOMQuadPoint::FromPoint of each.
    fn Constructor(
        &mut self,
        p1: DOMPointInit,
        p2: DOMPointInit,
        p3: DOMPointInit,
        p4: DOMPointInit,
    ) -> IDLResult<HostObjectRef> {
        let point = |p: &DOMPointInit| (p.x, p.y, p.z, p.w);
        Ok(self.Create(DOMQuadNative::FromPoints([
            point(&p1),
            point(&p2),
            point(&p3),
            point(&p4),
        ])))
    }
    /// DOMQuad::fromRect.
    fn fromRect(&mut self, other: DOMRectInit) -> IDLResult<HostObjectRef> {
        Ok(self.Create(DOMQuadNative::FromRect(other.x, other.y, other.width, other.height)))
    }
    fn p1(&self) -> IDLResult<HostObjectRef> {
        self.Point(0)
    }
    fn p2(&self) -> IDLResult<HostObjectRef> {
        self.Point(1)
    }
    fn p3(&self) -> IDLResult<HostObjectRef> {
        self.Point(2)
    }
    fn p4(&self) -> IDLResult<HostObjectRef> {
        self.Point(3)
    }
    /// DOMQuad::getBounds -> CalculateBounds: a new DOMRect over the
    /// NaN-safe extremes of the four points.
    fn getBounds(&mut self) -> IDLResult<HostObjectRef> {
        let [a, b, c, d] = &self.Quad()?.points;
        let (ax, bx, cx, dx) = (a.x.get(), b.x.get(), c.x.get(), d.x.get());
        let (ay, by, cy, dy) = (a.y.get(), b.y.get(), c.y.get(), d.y.get());
        let x = NanSafeMin4(ax, bx, cx, dx);
        let y = NanSafeMin4(ay, by, cy, dy);
        let width = NanSafeMax4(ax, bx, cx, dx) - x;
        let height = NanSafeMax4(ay, by, cy, dy) - y;
        Ok(self
            .wrappers
            .GeometryWrapper(GeometryObject::Rect(Rc::new(DOMRectNative::new(x, y, width, height, true)))))
    }
    /// DOMQuad::toJSONForBinding: an object whose p1 ... p4 are the quad's
    /// DOMPoint objects.
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        Ok(HostValue::Record(vec![
            ("p1".into(), HostValue::Object(self.Point(0)?)),
            ("p2".into(), HostValue::Object(self.Point(1)?)),
            ("p3".into(), HostValue::Object(self.Point(2)?)),
            ("p4".into(), HostValue::Object(self.Point(3)?)),
        ]))
    }
}

/// Dispatch `member` of DOMQuad on `quad` (`None` for the constructor or
/// a static operation).
pub fn DispatchDOMQuad(
    quad: Option<Rc<DOMQuadNative>>,
    wrappers: &dyn GeometryWrappers,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = DOMQuadBinding { quad, wrappers };
    crate::idl::DispatchDOMQuad(&mut binding, operation, member, arguments)
}
