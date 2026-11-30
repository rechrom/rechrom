//! Element geometry (Blink core/dom/element.cc getClientRects,
//! getBoundingClientRect) and core/geometry's DOMRectReadOnly, DOMRect and
//! DOMRectList (idl/dom_rect*.idl) behind their generated `<Name>Impl`
//! traits. Layout is reached only through the `doors::ReadElementGeometry`
//! door. The natives are wrapper objects of the Window's store, which the
//! facade lends as [`GeometryWrappers`].

use std::cell::Cell;
use std::rc::Rc;

use javascript::javascript_runtime::{HostObjectId, HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult};

use crate::doors::ReadElementGeometry;
use crate::idl::{DOMRectImpl, DOMRectInit, DOMRectListImpl, DOMRectReadOnlyImpl};

/// One used layout metric through the `doors::ReadUsedMetric` door; 0 when
/// unavailable, as Element.offsetWidth etc. read without a box.
pub fn UsedMetric(
    read: Option<&mut crate::doors::ReadUsedMetric>,
    receiver: HostObjectId,
    name: Option<&HostValue>,
) -> f64 {
    match (name, read) {
        (Some(HostValue::String(name)), Some(read)) => read(receiver, name).unwrap_or(0.0),
        _ => 0.0,
    }
}

/// A DOMRectReadOnly or DOMRect (dom_rect_read_only.h: `x_`, `y_`,
/// `width_`, `height_`); `writable` selects DOMRect.
pub struct DOMRectNative {
    pub x: Cell<f64>,
    pub y: Cell<f64>,
    pub width: Cell<f64>,
    pub height: Cell<f64>,
    pub writable: bool,
}

impl DOMRectNative {
    pub fn new(x: f64, y: f64, width: f64, height: f64, writable: bool) -> Self {
        Self {
            x: Cell::new(x),
            y: Cell::new(y),
            width: Cell::new(width),
            height: Cell::new(height),
            writable,
        }
    }
}

/// A DOMRectList (dom_rect_list.h `list_`).
pub struct DOMRectListNative {
    pub rects: Vec<Rc<DOMRectNative>>,
}

/// A geometry native the facade's store wraps.
pub enum GeometryObject {
    Rect(Rc<DOMRectNative>),
    List(Rc<DOMRectListNative>),
}

impl GeometryObject {
    /// The most derived interface (the wrapper's prototype).
    pub fn InterfaceName(&self) -> &'static str {
        match self {
            Self::Rect(rect) if rect.writable => "DOMRect",
            Self::Rect(_) => "DOMRectReadOnly",
            Self::List(_) => "DOMRectList",
        }
    }
    /// The native's identity (one wrapper per native).
    pub fn Identity(&self) -> usize {
        match self {
            Self::Rect(rect) => Rc::as_ptr(rect) as *const () as usize,
            Self::List(list) => Rc::as_ptr(list) as *const () as usize,
        }
    }
    /// Whether the native implements geometry interface `interface`.
    pub fn Implements(&self, interface: &str) -> bool {
        match (self, interface) {
            (Self::Rect(_), "DOMRectReadOnly") => true,
            (Self::Rect(rect), "DOMRect") => rect.writable,
            (Self::List(_), "DOMRectList") => true,
            _ => false,
        }
    }
}

/// The Window's wrapper store as the geometry bindings see it.
pub trait GeometryWrappers {
    /// The wrapper of `object` (one per native).
    fn GeometryWrapper(&self, object: GeometryObject) -> HostObjectRef;
}

/// The interfaces of this module.
pub fn IsGeometryInterface(interface: &str) -> bool {
    matches!(interface, "DOMRectReadOnly" | "DOMRect" | "DOMRectList")
}

/// geometry_util.h NanSafeMin / NanSafeMax.
fn NanSafeMin(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}
fn NanSafeMax(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// The receiver of one generated DOMRectReadOnly / DOMRect member: the
/// native (`None` for a constructor or static operation) and the store.
pub struct DOMRectBinding<'a> {
    pub rect: Option<Rc<DOMRectNative>>,
    pub wrappers: &'a dyn GeometryWrappers,
}

impl DOMRectBinding<'_> {
    fn Rect(&self) -> IDLResult<&Rc<DOMRectNative>> {
        self.rect
            .as_ref()
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Create(&self, x: f64, y: f64, width: f64, height: f64, writable: bool) -> HostObjectRef {
        self.wrappers.GeometryWrapper(GeometryObject::Rect(Rc::new(DOMRectNative::new(
            x, y, width, height, writable,
        ))))
    }
    fn Get(&self, field: fn(&DOMRectNative) -> &Cell<f64>) -> IDLResult<f64> {
        Ok(field(self.Rect()?).get())
    }
    fn Set(&self, field: fn(&DOMRectNative) -> &Cell<f64>, value: f64) -> IDLResult<()> {
        field(self.Rect()?).set(value);
        Ok(())
    }
}

// cpp: third_party/blink/renderer/core/geometry/dom_rect_read_only.cc
impl DOMRectReadOnlyImpl for DOMRectBinding<'_> {
    fn Constructor(&mut self, x: f64, y: f64, width: f64, height: f64) -> IDLResult<HostObjectRef> {
        Ok(self.Create(x, y, width, height, false))
    }
    /// dom_rect_read_only.cc FromRect.
    fn fromRect(&mut self, other: DOMRectInit) -> IDLResult<HostObjectRef> {
        Ok(self.Create(other.x, other.y, other.width, other.height, false))
    }
    fn x(&self) -> IDLResult<f64> {
        self.Get(|r| &r.x)
    }
    fn y(&self) -> IDLResult<f64> {
        self.Get(|r| &r.y)
    }
    fn width(&self) -> IDLResult<f64> {
        self.Get(|r| &r.width)
    }
    fn height(&self) -> IDLResult<f64> {
        self.Get(|r| &r.height)
    }
    fn top(&self) -> IDLResult<f64> {
        let r = self.Rect()?;
        Ok(NanSafeMin(r.y.get(), r.y.get() + r.height.get()))
    }
    fn right(&self) -> IDLResult<f64> {
        let r = self.Rect()?;
        Ok(NanSafeMax(r.x.get(), r.x.get() + r.width.get()))
    }
    fn bottom(&self) -> IDLResult<f64> {
        let r = self.Rect()?;
        Ok(NanSafeMax(r.y.get(), r.y.get() + r.height.get()))
    }
    fn left(&self) -> IDLResult<f64> {
        let r = self.Rect()?;
        Ok(NanSafeMin(r.x.get(), r.x.get() + r.width.get()))
    }
    /// dom_rect_read_only.cc toJSONForBinding: a new object with the eight
    /// attributes.
    fn toJSONForBinding(&mut self) -> IDLResult<HostValue> {
        let fields = [
            ("x", DOMRectReadOnlyImpl::x(self)?),
            ("y", DOMRectReadOnlyImpl::y(self)?),
            ("width", DOMRectReadOnlyImpl::width(self)?),
            ("height", DOMRectReadOnlyImpl::height(self)?),
            ("top", self.top()?),
            ("right", self.right()?),
            ("bottom", self.bottom()?),
            ("left", self.left()?),
        ];
        Ok(HostValue::Record(
            fields
                .into_iter()
                .map(|(name, value)| (name.to_owned(), HostValue::Number(value)))
                .collect(),
        ))
    }
}

// cpp: third_party/blink/renderer/core/geometry/dom_rect.cc
impl DOMRectImpl for DOMRectBinding<'_> {
    fn Constructor(&mut self, x: f64, y: f64, width: f64, height: f64) -> IDLResult<HostObjectRef> {
        Ok(self.Create(x, y, width, height, true))
    }
    /// dom_rect.cc FromRect.
    fn fromRect(&mut self, other: DOMRectInit) -> IDLResult<HostObjectRef> {
        Ok(self.Create(other.x, other.y, other.width, other.height, true))
    }
    fn x(&self) -> IDLResult<f64> {
        self.Get(|r| &r.x)
    }
    fn y(&self) -> IDLResult<f64> {
        self.Get(|r| &r.y)
    }
    fn width(&self) -> IDLResult<f64> {
        self.Get(|r| &r.width)
    }
    fn height(&self) -> IDLResult<f64> {
        self.Get(|r| &r.height)
    }
    fn setX(&mut self, value: f64) -> IDLResult<()> {
        self.Set(|r| &r.x, value)
    }
    fn setY(&mut self, value: f64) -> IDLResult<()> {
        self.Set(|r| &r.y, value)
    }
    fn setWidth(&mut self, value: f64) -> IDLResult<()> {
        self.Set(|r| &r.width, value)
    }
    fn setHeight(&mut self, value: f64) -> IDLResult<()> {
        self.Set(|r| &r.height, value)
    }
}

/// The receiver of one generated DOMRectList member.
pub struct DOMRectListBinding<'a> {
    pub list: Rc<DOMRectListNative>,
    pub wrappers: &'a dyn GeometryWrappers,
}

// cpp: third_party/blink/renderer/core/geometry/dom_rect_list.cc
impl DOMRectListImpl for DOMRectListBinding<'_> {
    fn length(&self) -> IDLResult<u32> {
        Ok(self.list.rects.len() as u32)
    }
    /// dom_rect_list.cc item: null past the end.
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        Ok(self
            .list
            .rects
            .get(index as usize)
            .map(|rect| self.wrappers.GeometryWrapper(GeometryObject::Rect(rect.clone()))))
    }
}

/// Dispatch `member` of geometry interface `interface` on `object` (`None`
/// for a constructor or static operation). `None` when the interface binds
/// no such member for `operation`.
pub fn DispatchGeometry(
    interface: &str,
    object: Option<&GeometryObject>,
    wrappers: &dyn GeometryWrappers,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    use crate::idl::{DispatchDOMRect, DispatchDOMRectList, DispatchDOMRectReadOnly};
    let result = match (interface, object) {
        ("DOMRectList", Some(GeometryObject::List(list))) => {
            let mut binding = DOMRectListBinding {
                list: list.clone(),
                wrappers,
            };
            DispatchDOMRectList(&mut binding, operation, member, arguments)
        }
        ("DOMRectReadOnly" | "DOMRect", None | Some(GeometryObject::Rect(_))) => {
            let mut binding = DOMRectBinding {
                rect: match object {
                    Some(GeometryObject::Rect(rect)) => Some(rect.clone()),
                    _ => None,
                },
                wrappers,
            };
            if interface == "DOMRect" {
                DispatchDOMRect(&mut binding, operation, member, arguments)
            } else {
                DispatchDOMRectReadOnly(&mut binding, operation, member, arguments)
            }
        }
        _ => None,
    }?;
    result.handled.then_some(result)
}

/// Element::getClientRects (element.cc): the client rects as a new
/// DOMRectList of DOMRects.
pub fn ClientRects(read: Option<&mut ReadElementGeometry>, receiver: HostObjectId) -> GeometryObject {
    let rects = read.map(|read| read(receiver)).unwrap_or_default();
    GeometryObject::List(Rc::new(DOMRectListNative {
        rects: rects
            .into_iter()
            .map(|r| Rc::new(DOMRectNative::new(r.x, r.y, r.width, r.height, true)))
            .collect(),
    }))
}

/// Element::GetBoundingClientRectNoLifecycleUpdate (element.cc): the union
/// of the client rects' bounding boxes (gfx::RectF::Union skips an empty
/// rect and replaces an empty one), an empty rect without any.
pub fn BoundingClientRect(read: Option<&mut ReadElementGeometry>, receiver: HostObjectId) -> GeometryObject {
    let rects = read.map(|read| read(receiver)).unwrap_or_default();
    let empty = |r: &(f64, f64, f64, f64)| r.2 <= 0.0 || r.3 <= 0.0;
    let mut result: Option<(f64, f64, f64, f64)> = None;
    for rect in rects {
        let rect = (rect.x, rect.y, rect.width, rect.height);
        result = Some(match result {
            None => rect,
            Some(current) if empty(&rect) => current,
            Some(current) if empty(&current) => rect,
            Some((x, y, w, h)) => {
                let left = x.min(rect.0);
                let top = y.min(rect.1);
                let right = (x + w).max(rect.0 + rect.2);
                let bottom = (y + h).max(rect.1 + rect.3);
                (left, top, right - left, bottom - top)
            }
        });
    }
    let (x, y, width, height) = result.unwrap_or_default();
    GeometryObject::Rect(Rc::new(DOMRectNative::new(x, y, width, height, true)))
}
