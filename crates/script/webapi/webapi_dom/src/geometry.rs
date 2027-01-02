//! Element geometry (Blink core/dom/element.cc getClientRects,
//! getBoundingClientRect) and core/geometry's DOMRectReadOnly, DOMRect and
//! DOMRectList (idl/dom_rect*.idl) behind their generated `<Name>Impl`
//! traits. Layout is reached only through the `doors::ReadElementGeometry`
//! door. The natives are wrapper objects of the Window's store, which the
//! facade lends as [`GeometryWrappers`].

pub use webapi_bindings::bootstrap::DOM_GEOMETRY_AVAILABLE as AVAILABLE;

use std::cell::Cell;
use std::rc::Rc;

use foundation::paint_rect::PaintRect;
use javascript::javascript_runtime::{HostObjectId, HostObjectRef, HostResult, HostValue};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult};

use crate::doors::{ElementGeometry, ReadElementGeometry};
use crate::idl::{DOMRectImpl, DOMRectInit, DOMRectListImpl, DOMRectReadOnlyImpl};

/// V8Element::ToWrappable: the native Element of wrapper `receiver`, the
/// `dom::Element` of the Window's Document arena (a node wrapper's
/// identity is its node's id there); `None` for any other node.
pub fn ElementFor(document: &std::cell::RefCell<dom::DOM>, receiver: HostObjectId) -> Option<dom::Element> {
    let owner = document.borrow();
    let document = owner.GetDocument();
    document.FindNodeById(receiver).and_then(|index| document.ElementHandle(index))
}

/// One used layout metric of `element` through the
/// `doors::ReadUsedMetric` door; 0 when unavailable, as
/// Element.offsetWidth etc. read without a box.
pub fn UsedMetric(
    read: Option<&mut crate::doors::ReadUsedMetric>,
    element: Option<dom::Element>,
    name: Option<&HostValue>,
) -> f64 {
    match (name, read, element) {
        (Some(HostValue::String(name)), Some(read), Some(element)) => read(element, name).unwrap_or(0.0),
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
    /// A DOMMatrixReadOnly / DOMMatrix (`dom_matrix`).
    Matrix(Rc<crate::dom_matrix::DOMMatrixNative>),
    /// A DOMPointReadOnly / DOMPoint (`dom_point`).
    Point(Rc<crate::dom_point::DOMPointNative>),
    /// A DOMQuad (`dom_quad`).
    Quad(Rc<crate::dom_quad::DOMQuadNative>),
}

impl GeometryObject {
    /// The most derived interface (the wrapper's prototype).
    pub fn InterfaceName(&self) -> &'static str {
        match self {
            Self::Rect(rect) if rect.writable => "DOMRect",
            Self::Rect(_) => "DOMRectReadOnly",
            Self::List(_) => "DOMRectList",
            Self::Matrix(matrix) if matrix.writable => "DOMMatrix",
            Self::Matrix(_) => "DOMMatrixReadOnly",
            Self::Point(point) if point.writable => "DOMPoint",
            Self::Point(_) => "DOMPointReadOnly",
            Self::Quad(_) => "DOMQuad",
        }
    }
    /// The native's identity (one wrapper per native).
    pub fn Identity(&self) -> usize {
        match self {
            Self::Rect(rect) => Rc::as_ptr(rect) as *const () as usize,
            Self::List(list) => Rc::as_ptr(list) as *const () as usize,
            Self::Matrix(matrix) => Rc::as_ptr(matrix) as *const () as usize,
            Self::Point(point) => Rc::as_ptr(point) as *const () as usize,
            Self::Quad(quad) => Rc::as_ptr(quad) as *const () as usize,
        }
    }
    /// Whether the native implements geometry interface `interface`.
    pub fn Implements(&self, interface: &str) -> bool {
        match (self, interface) {
            (Self::Rect(_), "DOMRectReadOnly") => true,
            (Self::Rect(rect), "DOMRect") => rect.writable,
            (Self::List(_), "DOMRectList") => true,
            (Self::Matrix(_), "DOMMatrixReadOnly") => true,
            (Self::Matrix(matrix), "DOMMatrix") => matrix.writable,
            (Self::Point(_), "DOMPointReadOnly") => true,
            (Self::Point(point), "DOMPoint") => point.writable,
            (Self::Quad(_), "DOMQuad") => true,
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
        || IsExtendedGeometryInterface(interface)
}

pub fn IsExtendedGeometryInterface(interface: &str) -> bool {
    AVAILABLE && matches!(interface, "DOMMatrixReadOnly" | "DOMMatrix" | "DOMPointReadOnly" | "DOMPoint" | "DOMQuad")
}

/// geometry_util.h NanSafeMin / NanSafeMax.
pub(crate) fn NanSafeMin(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}
pub(crate) fn NanSafeMax(a: f64, b: f64) -> f64 {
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
        ("DOMMatrixReadOnly" | "DOMMatrix", None | Some(GeometryObject::Matrix(_))) if AVAILABLE => {
            let matrix = match object {
                Some(GeometryObject::Matrix(matrix)) => Some(matrix.clone()),
                _ => None,
            };
            crate::dom_matrix::DispatchDOMMatrixFamily(interface, matrix, wrappers, operation, member, arguments)
        }
        ("DOMPointReadOnly" | "DOMPoint", None | Some(GeometryObject::Point(_))) if AVAILABLE => {
            let point = match object {
                Some(GeometryObject::Point(point)) => Some(point.clone()),
                _ => None,
            };
            crate::dom_point::DispatchDOMPointFamily(interface, point, wrappers, operation, member, arguments)
        }
        ("DOMQuad", None | Some(GeometryObject::Quad(_))) if AVAILABLE => {
            let quad = match object {
                Some(GeometryObject::Quad(quad)) => Some(quad.clone()),
                _ => None,
            };
            crate::dom_quad::DispatchDOMQuad(quad, wrappers, operation, member, arguments)
        }
        _ => None,
    }?;
    result.handled.then_some(result)
}

/// Element::getClientRects (element.cc): the client rects as a new
/// DOMRectList of DOMRects.
pub fn ClientRects(read: Option<&mut ReadElementGeometry>, element: Option<dom::Element>) -> GeometryObject {
    let mut rects = Vec::new();
    if let Some((read, element)) = read.zip(element) {
        read(element, ElementGeometry::ClientRects(&mut rects));
    }
    RectList(rects)
}

/// A new DOMRectList of DOMRects over `rects` (DOMRectList(quads),
/// dom_rect_list.cc), in order.
pub fn RectList(rects: Vec<PaintRect>) -> GeometryObject {
    GeometryObject::List(Rc::new(DOMRectListNative {
        rects: rects
            .into_iter()
            .map(|r| Rc::new(DOMRectNative::new(r.x, r.y, r.width, r.height, true)))
            .collect(),
    }))
}

/// Element::GetBoundingClientRectNoLifecycleUpdate (element.cc:3455-3467).
/// Request the union before zoom adjustment, including for fragmented boxes.
pub fn BoundingClientRect(read: Option<&mut ReadElementGeometry>, element: Option<dom::Element>) -> GeometryObject {
    let mut bounds = PaintRect::default();
    if let Some((read, element)) = read.zip(element) {
        read(element, ElementGeometry::BoundingClientRect(&mut bounds));
    }
    dom_rect(bounds)
}

// Blink core/dom/element.cc:3443-3454, ui/gfx/geometry/rect_f.cc:134-143.
// An empty accumulator is replaced even when the next rect is empty.
fn union_rects(rects: &[PaintRect]) -> PaintRect {
    let mut bounds = PaintRect::default();
    for &rect in rects {
        if bounds.is_empty() {
            bounds = rect;
        } else {
            bounds.union(rect);
        }
    }
    bounds
}

/// Range::BoundingRect (core/dom/range.cc:1821-1832) explicitly falls
/// back to the first quad if every rectangle is empty, including carets.
pub fn BoundingRect(rects: Vec<PaintRect>) -> GeometryObject {
    let bounds = union_rects(&rects);
    if bounds.is_empty() {
        return dom_rect(rects.first().copied().unwrap_or_default());
    }
    dom_rect(bounds)
}

fn dom_rect(rect: PaintRect) -> GeometryObject {
    GeometryObject::Rect(Rc::new(DOMRectNative::new(
        rect.x, rect.y, rect.width, rect.height, true,
    )))
}

#[cfg(test)]
mod client_bounds_tests {
    use super::*;

    #[test]
    fn empty_range_uses_the_first_line_box_instead_of_the_empty_union() {
        let first = PaintRect {
            x: 18.,
            y: 74.,
            width: 32.,
            height: 0.,
        };
        let last = PaintRect { y: 92., ..first };
        assert_eq!(union_rects(&[first, last]), last);
        let GeometryObject::Rect(range) = BoundingRect(vec![first, last]) else {
            panic!("range must yield a DOMRect")
        };
        assert_eq!(range.y.get(), first.y);
        assert_eq!(union_rects(&[]), PaintRect::default());
    }

    #[test]
    fn empty_lines_do_not_enlarge_a_nonempty_union() {
        let empty = PaintRect {
            x: 80.,
            y: 90.,
            ..Default::default()
        };
        let a = PaintRect {
            x: 10.,
            y: 20.,
            width: 30.,
            height: 10.,
        };
        let b = PaintRect {
            x: 5.,
            y: 15.,
            width: 12.,
            height: 20.,
        };
        let bounds = union_rects(&[empty, a, b, empty]);
        assert_eq!(
            bounds,
            PaintRect {
                x: 5.,
                y: 15.,
                width: 35.,
                height: 20.
            }
        );
    }
}

/// Element.scrollTop / scrollLeft (element.cc:2678-2690 and the setters):
/// the `scrollOffset` host call on the element at arena index `node` (its
/// `dom::Element` names it to the doors) with an axis ("x" / "y") and,
/// for a write, the new value. A read
/// synchronously updates layout through the used-metric door and reads the
/// offset from the box's PaintLayerScrollableArea, its only owner; a write
/// clamps to the scroll range and goes through the Page's scroll door
/// (without one there is no scrollable area to move). The result is the
/// offset in CSS pixels of the element's zoom.
pub fn ElementScrollOffset(
    document: &std::cell::RefCell<dom::DOM>,
    node: usize,
    arguments: &[HostValue],
    mut read_metric: Option<&mut crate::doors::ReadUsedMetric>,
    write_scroll: Option<&mut crate::doors::WriteElementScroll>,
) -> HostResult {
    let Some(HostValue::String(axis)) = arguments.first() else {
        return webapi_bindings::host_result::type_error("Invalid scroll axis");
    };
    // Element::scrollTop/scrollLeft synchronously update layout before
    // reading the scrollable area's offset (element.cc:2678-2690). The
    // native metric boundary performs that measurement/overflow clamp.
    let element = document.borrow().GetDocument().ElementHandle(node);
    let mut offset = foundation::LayoutOffset::default();
    if let (Some(read), Some(element)) = (read_metric.as_deref_mut(), element) {
        offset.x = read(element, "scrollOffsetLeft").unwrap_or(0.0);
        offset.y = read(element, "scrollOffsetTop").unwrap_or(0.0);
    }
    let zoom = document
        .borrow()
        .GetDocument()
        .ResolvedStyleFor(node)
        .and_then(|resolved| resolved.ComputedStyle())
        .map_or(1.0, |style| style.EffectiveZoom() as f64);
    if let Some(HostValue::Number(value)) = arguments.get(1) {
        let mut value = if value.is_finite() { *value } else { 0.0 };
        if let (Some(read), Some(element)) = (read_metric.as_deref_mut(), element) {
            let (minimum, maximum) = if axis == "x" {
                ("minimumScrollLeft", "maximumScrollLeft")
            } else {
                ("minimumScrollTop", "maximumScrollTop")
            };
            let minimum = read(element, minimum).unwrap_or(0.0);
            let maximum = read(element, maximum).unwrap_or(minimum).max(minimum);
            value = value.clamp(minimum, maximum);
        }
        if axis == "x" {
            offset.x = value * zoom
        } else {
            offset.y = value * zoom
        }
        if let (Some(write), Some(element)) = (write_scroll, element) {
            write(element, crate::doors::ElementScroll {
                offset,
                behavior: "auto",
                relative: false,
            })
        }
    }
    // AdjustForAbsoluteZoom::AdjustScroll (adjust_for_absolute_zoom.h):
    // the float scroll offset divided by the float EffectiveZoom, in float
    // arithmetic (a double division of the float values would expose
    // 24.9999996 for a 25px offset at zoom 0.8).
    let adjust_scroll = |value: f64| {
        let zoom = zoom as f32;
        let value = value as f32;
        f64::from(if zoom == 1.0 { value } else { value / zoom })
    };
    webapi_bindings::host_result::value(HostValue::Number(if axis == "x" {
        adjust_scroll(offset.x)
    } else {
        adjust_scroll(offset.y)
    }))
}

/// One Element.scroll / scrollTo / scrollBy call (element.idl's
/// `Promise<ScrollResult>` overloads over ScrollToOptions,
/// scroll_to_options.idl): the generated bootstrap's selected overload
/// index, then either the dictionary's members in order (behavior, left,
/// top; an absent member is undefined) or `(x, y)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementScrollRequest {
    /// scrollBy (ScrollLayoutBoxBy / ScrollFrameBy).
    pub relative: bool,
    pub left: Option<f64>,
    pub top: Option<f64>,
    /// The ScrollBehavior enum value ("auto", "instant", "smooth").
    pub behavior: &'static str,
}

/// Element::scrollTo(x, y) / scrollBy(x, y) build a ScrollToOptions with
/// both members (element.cc:2890-2897, 2927-2934); the dictionary overload
/// keeps its members (ScrollOptions' behavior defaults to "auto"). `None`
/// for a member that is not one of these operations. An invalid
/// ScrollBehavior is the dictionary conversion's TypeError.
pub fn ReadElementScroll(
    member: &str,
    arguments: &[HostValue],
) -> Option<Result<ElementScrollRequest, IDLException>> {
    let relative = match member {
        "scroll" | "scrollTo" => false,
        "scrollBy" => true,
        _ => return None,
    };
    let number = |value: Option<&HostValue>| match value {
        Some(HostValue::Number(value)) => Some(*value),
        _ => None,
    };
    Some(match arguments {
        [HostValue::Number(index), rest @ ..] if *index == 1.0 => Ok(ElementScrollRequest {
            relative,
            left: Some(number(rest.first()).unwrap_or(f64::NAN)),
            top: Some(number(rest.get(1)).unwrap_or(f64::NAN)),
            behavior: "auto",
        }),
        [HostValue::Number(_), rest @ ..] => {
            let behavior = match rest.first() {
                Some(HostValue::String(value)) => match value.as_str() {
                    "auto" => Ok("auto"),
                    "instant" => Ok("instant"),
                    "smooth" => Ok("smooth"),
                    other => Err(IDLException::TypeError(format!(
                        "Failed to execute '{member}' on 'Element': The provided value '{other}' is not a valid enum value of type ScrollBehavior."
                    ))),
                },
                _ => Ok("auto"),
            };
            behavior.map(|behavior| ElementScrollRequest {
                relative,
                left: number(rest.get(1)),
                top: number(rest.get(2)),
                behavior,
            })
        }
        _ => Err(IDLException::TypeError("Illegal invocation".into())),
    })
}

/// ScrollableArea::NormalizeNonFiniteScroll (scrollable_area.cc): a
/// non-finite coordinate scrolls to 0.
fn NormalizeNonFiniteScroll(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

/// Element::ScrollLayoutBoxTo / ScrollLayoutBoxBy (element.cc:2985-3091)
/// for an element that is not the scrolling element (the caller routes
/// that one to the viewport: ScrollFrameTo / ScrollFrameBy, element.cc:
/// 3093-3170). After the element's layout update (the used-metric door,
/// Document::UpdateStyleAndLayoutForNode at element.cc:2956-2957), the new
/// offset is the current one with each present member replaced (scrollTo)
/// or displaced (scrollBy) in the box's zoomed pixels, clamped to the
/// scroll range, and written through the Page's scroll door as one
/// programmatic scroll. A box without a scroll range on either axis has no
/// scrollable area that can move, so nothing is written. The resolver
/// settles either way (the caller's).
pub fn ScrollElementBox(
    document: &std::cell::RefCell<dom::DOM>,
    node: usize,
    request: &ElementScrollRequest,
    mut read_metric: Option<&mut crate::doors::ReadUsedMetric>,
    write_scroll: Option<&mut crate::doors::WriteElementScroll>,
) {
    // InActiveDocument (element.cc:2945-2947).
    if !document.borrow().GetDocument().IsConnectedToDocument(node) {
        return;
    }
    let element = document.borrow().GetDocument().ElementHandle(node);
    let mut range = |minimum: &str, maximum: &str| -> Option<(f64, f64)> {
        let (read, element) = (read_metric.as_deref_mut()?, element?);
        let minimum = read(element, minimum)?;
        let maximum = read(element, maximum).unwrap_or(minimum).max(minimum);
        Some((minimum, maximum))
    };
    let horizontal = range("minimumScrollLeft", "maximumScrollLeft");
    let vertical = range("minimumScrollTop", "maximumScrollTop");
    let scrollable = |range: Option<(f64, f64)>| range.is_some_and(|(min, max)| max > min);
    if read_metric.is_some() && !scrollable(horizontal) && !scrollable(vertical) {
        return;
    }
    // The box's PaintLayerScrollableArea owns the current offset.
    let mut current = foundation::LayoutOffset::default();
    if let (Some(read), Some(element)) = (read_metric.as_deref_mut(), element) {
        current.x = read(element, "scrollOffsetLeft").unwrap_or(0.0);
        current.y = read(element, "scrollOffsetTop").unwrap_or(0.0);
    }
    let zoom = document
        .borrow()
        .GetDocument()
        .ResolvedStyleFor(node)
        .and_then(|resolved| resolved.ComputedStyle())
        .map_or(1.0, |style| style.EffectiveZoom() as f64);
    let axis = |value: Option<f64>, current: f64, range: Option<(f64, f64)>| -> f64 {
        let target = match value {
            Some(value) if request.relative => current + NormalizeNonFiniteScroll(value) * zoom,
            Some(value) => NormalizeNonFiniteScroll(value) * zoom,
            None => current,
        };
        // SetProgrammaticScrollOffset clamps to the scrollable range (the
        // metrics are in the element's CSS pixels).
        match range {
            Some((minimum, maximum)) => target.clamp(minimum * zoom, maximum * zoom),
            None => target,
        }
    };
    let mut offset = current;
    offset.x = axis(request.left, current.x, horizontal);
    offset.y = axis(request.top, current.y, vertical);
    // The scrollable area also handles no-ops: they cancel an outstanding
    // programmatic animation on this element.
    if let (Some(write), Some(element)) = (write_scroll, element) {
        write(element, crate::doors::ElementScroll {
            offset,
            behavior: request.behavior,
            relative: request.relative,
        })
    }
}
