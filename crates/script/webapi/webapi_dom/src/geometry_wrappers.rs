//! The core/geometry wrappers (DOMRectReadOnly, DOMRect, DOMRectList of
//! `geometry`) in the Window's native wrapper store: the routing of their
//! generated members, constructors and static operations plus
//! Element.getClientRects / getBoundingClientRect, and Element's CSSOM View
//! scroll members (element.cc) over the Layout doors.

use std::cell::RefCell;
use std::rc::Rc;

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{HostContinuation, HostResult, HostValue, JavaScriptHostRuntime};
use webapi_bindings::host_result::{type_error, unhandled, value};
use webapi_bindings::idl::IDLOperation;

use crate::doors::{ReadElementGeometry, ReadUsedMetric, WriteElementScroll};
use crate::geometry::{self, GeometryObject, GeometryWrappers};
use crate::script_wrappers::{DOMObjectStore, NativeGeometry, NativeOfStore};

fn Geometry(store: &impl DOMObjectStore, id: u64) -> Option<Rc<NativeGeometry>> {
    NativeOfStore(store, id)
}

/// Whether wrapper `receiver` implements geometry interface `interface`.
pub fn GeometryImplements(store: &impl DOMObjectStore, receiver: u64, interface: &str) -> bool {
    Geometry(store, receiver).is_some_and(|native| native.0.Implements(interface))
}

/// Whether wrapper `receiver` is a DOMRectList (its indexed properties are
/// intercepted).
pub fn IsGeometryList(store: &impl DOMObjectStore, receiver: u64) -> bool {
    Geometry(store, receiver).is_some_and(|native| matches!(native.0, GeometryObject::List(_)))
}

/// A member of the generated geometry interfaces on wrapper `receiver`:
/// the most derived interface declaring it (DOMRect, then
/// DOMRectReadOnly). A DOMRectList's indexed property is its item. `None`
/// when `receiver` is not a geometry wrapper.
pub fn DispatchGeneratedGeometry(
    store: &impl DOMObjectStore,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let native = Geometry(store, receiver)?;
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
                    store,
                    IDLOperation::Call,
                    "item",
                    &[HostValue::Number(index as f64)],
                )?;
                // A missing index is not a property (undefined).
                return Some(if matches!(result.value, HostValue::Null(_)) {
                    unhandled()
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
        GeometryObject::Matrix(matrix) if matrix.writable => &["DOMMatrix", "DOMMatrixReadOnly"],
        GeometryObject::Matrix(_) => &["DOMMatrixReadOnly"],
        GeometryObject::Point(point) if point.writable => &["DOMPoint", "DOMPointReadOnly"],
        GeometryObject::Point(_) => &["DOMPointReadOnly"],
        GeometryObject::Quad(_) => &["DOMQuad"],
    };
    for interface in interfaces {
        if let Some(result) =
            geometry::DispatchGeometry(interface, Some(&native.0), store, operation, member, arguments)
        {
            return Some(result);
        }
    }
    Some(unhandled())
}

/// The generated geometry constructors (`__idlConstruct`) and static
/// fromRect (`__idlStatic`). `None` for another interface.
pub fn ConstructGeometry(
    store: &impl DOMObjectStore,
    interface: &str,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    if !geometry::IsGeometryInterface(interface) {
        return None;
    }
    Some(
        geometry::DispatchGeometry(interface, None, store, operation, member, arguments)
            .unwrap_or_else(|| type_error("Illegal constructor")),
    )
}

/// Element.getClientRects / getBoundingClientRect (element.cc) over the
/// Page's geometry door: a new DOMRectList / DOMRect wrapper.
pub fn ElementGeometryCall(
    store: &impl DOMObjectStore,
    document: &RefCell<DOM>,
    read_geometry: Option<&mut ReadElementGeometry>,
    receiver: u64,
    member: &str,
) -> Option<HostResult> {
    let object = match member {
        "getClientRects" => geometry::ClientRects(read_geometry, geometry::ElementFor(document, receiver)),
        "getBoundingClientRect" => {
            geometry::BoundingClientRect(read_geometry, geometry::ElementFor(document, receiver))
        }
        _ => return None,
    };
    let wrapper = store.GeometryWrapper(object);
    Some(value(HostValue::Object(wrapper)))
}

/// Range.getClientRects / getBoundingClientRect (range.cc:1681-1695,
/// 1807-1833) on the live range `range`: the area's
/// GetBorderAndTextQuads node walk, the Page's range geometry door (after
/// Document::UpdateStyleAndLayout) for the quads, and a new DOMRectList /
/// DOMRect wrapper. `None` for another member.
pub fn RangeGeometryCall(
    store: &impl DOMObjectStore,
    document: &RefCell<DOM>,
    read_range_geometry: Option<&mut crate::doors::ReadRangeGeometry>,
    range: &dom::DOMRangeHandle,
    member: &str,
) -> Option<HostResult> {
    if !matches!(member, "getClientRects" | "getBoundingClientRect") {
        return None;
    }
    let sources = {
        let owner = document.borrow();
        let tree = owner.GetDocument();
        tree.Range(range)
            .map(|range| crate::range::BorderAndTextQuadSources(tree, range))
            .unwrap_or_default()
    };
    // The door runs the lifecycle, which borrows the Document mutably: no
    // Document borrow is held across it.
    let rects = read_range_geometry
        .map(|read| read(&sources))
        .unwrap_or_default();
    let object = if member == "getClientRects" {
        geometry::RectList(rects)
    } else {
        geometry::BoundingRect(rects)
    };
    let wrapper = store.GeometryWrapper(object);
    Some(value(HostValue::Object(wrapper)))
}

/// CaretPosition.getClientRect (caret_position.cc): the bounding client
/// rect of a new Range collapsed at (`node_id`, `offset`), through the same
/// GetBorderAndTextQuads walk and range geometry door as
/// Range::getBoundingClientRect.
pub fn CollapsedRangeBoundingRect(
    store: &impl DOMObjectStore,
    document: &RefCell<DOM>,
    read_range_geometry: Option<&mut crate::doors::ReadRangeGeometry>,
    node_id: u64,
    offset: usize,
) -> HostResult {
    let point = dom::DOMBoundaryPoint { node_id, offset };
    let sources = {
        let owner = document.borrow();
        crate::range::BorderAndTextQuadSources(
            owner.GetDocument(),
            dom::DOMStaticRange {
                start: point,
                end: point,
            },
        )
    };
    let rects = read_range_geometry
        .map(|read| read(&sources))
        .unwrap_or_default();
    let wrapper = store.GeometryWrapper(geometry::BoundingRect(rects));
    value(HostValue::Object(wrapper))
}
/// A used metric of an element (offset*, client*, scroll* sizes) from the
/// Layout metric door (`geometry::UsedMetric`).
pub fn UsedMetric(
    document: &RefCell<DOM>,
    read_metric: Option<&mut ReadUsedMetric>,
    receiver: u64,
    name: &str,
) -> HostResult {
    let element = geometry::ElementFor(document, receiver);
    let metric = geometry::UsedMetric(read_metric, element, Some(&HostValue::String(name.into())));
    value(HostValue::Number(metric))
}

fn NodeIndex(document: &RefCell<DOM>, id: u64) -> Option<usize> {
    document.borrow().GetDocument().FindNodeById(id)
}

/// Element.scrollTop / scrollLeft (`geometry::ElementScrollOffset`): the
/// axis, then a setter's value.
pub fn ElementScrollOffset(
    document: &RefCell<DOM>,
    read_metric: Option<&mut ReadUsedMetric>,
    write_scroll: Option<&mut WriteElementScroll>,
    receiver: u64,
    arguments: &[HostValue],
) -> HostResult {
    let Some(node) = NodeIndex(document, receiver) else {
        return type_error("Scrolling requires an element");
    };
    geometry::ElementScrollOffset(document, node, arguments, read_metric, write_scroll)
}

/// The CSSOM View attributes of the generated Element (element.idl
/// scrollTop / scrollLeft / scrollWidth / scrollHeight / clientTop /
/// clientLeft / clientWidth / clientHeight; element.cc): host members
/// answered by the Layout doors. `setter` carries a setter's converted
/// value.
pub fn ElementScrollAttribute(
    document: &RefCell<DOM>,
    read_metric: Option<&mut ReadUsedMetric>,
    write_scroll: Option<&mut WriteElementScroll>,
    receiver: u64,
    interface: &str,
    member: &str,
    setter: Option<&[HostValue]>,
) -> Option<HostResult> {
    if interface != "Element" {
        return None;
    }
    match member {
        "scrollTop" | "scrollLeft" => {
            let axis = HostValue::String(if member == "scrollLeft" { "x" } else { "y" }.into());
            let mut arguments = vec![axis];
            if let Some(value) = setter {
                arguments.push(value.first().cloned().unwrap_or(HostValue::Number(0.0)));
            }
            let result = ElementScrollOffset(document, read_metric, write_scroll, receiver, &arguments);
            Some(if setter.is_some() && result.exception.is_none() {
                HostResult::default()
            } else {
                result
            })
        }
        "scrollWidth" | "scrollHeight" | "clientTop" | "clientLeft" | "clientWidth" | "clientHeight" => {
            if setter.is_some() {
                return None;
            }
            Some(UsedMetric(document, read_metric, receiver, member))
        }
        _ => None,
    }
}

/// The ScrollPromiseResolver's promise of a programmatic scroll that ran
/// now: resolved with a ScrollResult {interrupted: false} in a task posted
/// by `post_task` on the Window's host task queue (ResolvePromiseIfIdle).
fn ResolvedScrollPromise(
    post_task: Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool>,
) -> HostContinuation {
    Box::new(move |runtime| {
        let capability = match runtime.NewPromiseCapability() {
            Ok(capability) => capability,
            Err(exception) => {
                return HostResult {
                    exception: Some(exception),
                    ..Default::default()
                }
            }
        };
        let resolve = capability.resolve;
        post_task(Box::new(move |runtime| {
            let _ = runtime.CallValue(
                &HostValue::JavaScriptFunction(resolve),
                &HostValue::default(),
                &[HostValue::Record(vec![("interrupted".into(), HostValue::Boolean(false))])],
            );
        }));
        value(capability.promise)
    })
}

/// A V8ScrollLogicalPosition / V8ScrollBehavior member the generated
/// dictionary conversion validated (`idlEnumValue`); an absent member is
/// the dictionary default "auto".
fn ScrollEnumMember(value: Option<&HostValue>) -> &'static str {
    match value {
        Some(HostValue::String(value)) => match value.as_str() {
            "start" => "start",
            "center" => "center",
            "end" => "end",
            "nearest" => "nearest",
            "instant" => "instant",
            "smooth" => "smooth",
            _ => "auto",
        },
        _ => "auto",
    }
}

/// Element.scrollIntoView / scrollIntoViewIfNeeded (generated host members
/// of Element). scrollIntoView's `(ScrollIntoViewOptions or boolean) arg =
/// {}` crosses as the union wire (is-dictionary, the primitive value, then
/// the dictionary members behavior, block, container, inline); Element::
/// scrollIntoView (element.cc:2270-2294) turns a boolean into block "start"
/// (true) or "end" (false) with inline "nearest", then
/// scrollIntoViewWithOptions runs the scroll now through the Page's door
/// and returns the ScrollPromiseResolver's promise. The `container` member
/// (ScrollIntoViewContainerNearest) is not translated: every ancestor
/// scroller is scrolled. scrollIntoViewIfNeeded(optional boolean
/// centerIfNeeded) defaults to true (element.h) and returns undefined.
/// `None` for another member or a receiver that is not an element.
pub fn PrepareScrollIntoView(
    document: &RefCell<DOM>,
    scroll_into_view: Option<&mut crate::doors::ScrollElementIntoView>,
    post_task: Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool>,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostContinuation> {
    use crate::doors::ScrollIntoViewRequest;
    let request = match member {
        "scrollIntoView" => match arguments {
            [HostValue::Boolean(false), HostValue::Boolean(align_to_top), ..] => {
                ScrollIntoViewRequest::Options {
                    block: if *align_to_top { "start" } else { "end" },
                    inline: "nearest",
                    behavior: "auto",
                }
            }
            [HostValue::Boolean(true), _, behavior, block, _container, inline, ..] => {
                ScrollIntoViewRequest::Options {
                    block: ScrollEnumMember(Some(block)),
                    inline: ScrollEnumMember(Some(inline)),
                    behavior: ScrollEnumMember(Some(behavior)),
                }
            }
            // The omitted optional argument: its default `{}`.
            _ => ScrollIntoViewRequest::Options {
                block: "auto",
                inline: "auto",
                behavior: "auto",
            },
        },
        "scrollIntoViewIfNeeded" => ScrollIntoViewRequest::IfNeeded {
            center_if_needed: !matches!(arguments.first(), Some(HostValue::Boolean(false))),
        },
        _ => return None,
    };
    let element = geometry::ElementFor(document, receiver)?;
    if let Some(scroll_into_view) = scroll_into_view {
        scroll_into_view(element, request);
    }
    if member == "scrollIntoViewIfNeeded" {
        return Some(Box::new(|_| HostResult::default()));
    }
    Some(ResolvedScrollPromise(post_task))
}

/// Element.scroll / scrollTo / scrollBy (generated host members of
/// Element): Element::scrollTo / scrollBy (element.cc:2899-2967) run the
/// scroll now (`geometry`; the scrolling element's is the viewport's,
/// ScrollFrameTo / ScrollFrameBy through `scroll_viewport`, the Window
/// area's viewport scroll with its `viewportScroll` arguments, lent the
/// element scroll door it falls back to), and the
/// continuation returns the ScrollPromiseResolver's promise, resolved with
/// a ScrollResult {interrupted: false} in a task posted by `post_task` on
/// the Window's host task queue (ResolvePromiseIfIdle: the programmatic
/// scroll is not animated by these doors). A conversion error rejects the
/// promise.
pub fn PrepareElementScroll(
    document: &RefCell<DOM>,
    read_metric: Option<&mut ReadUsedMetric>,
    write_scroll: Option<&mut WriteElementScroll>,
    scroll_viewport: &mut dyn FnMut(&[HostValue], Option<&mut WriteElementScroll>),
    post_task: Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool>,
    receiver: u64,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostContinuation> {
    let request = geometry::ReadElementScroll(member, arguments)?;
    let node = NodeIndex(document, receiver)?;
    let request = match request {
        Ok(request) => request,
        Err(error) => {
            let result = error.IntoHostResult();
            return Some(Box::new(move |_| result));
        }
    };
    let scrolling_element = {
        let owner = document.borrow();
        let document = owner.GetDocument();
        document
            .Node(document.Root())
            .Children()
            .iter()
            .copied()
            .find(|&child| document.Node(child).Type() == DOMNodeType::kElement)
            == Some(node)
    };
    if scrolling_element {
        let coordinate =
            |value: Option<f64>| value.map_or(HostValue::Undefined(Default::default()), HostValue::Number);
        scroll_viewport(
            &[
                HostValue::Boolean(request.relative),
                coordinate(request.left),
                coordinate(request.top),
                HostValue::String(request.behavior.into()),
            ],
            write_scroll,
        );
    } else {
        geometry::ScrollElementBox(document, node, &request, read_metric, write_scroll);
    }
    Some(Box::new(move |runtime| {
        let capability = match runtime.NewPromiseCapability() {
            Ok(capability) => capability,
            Err(exception) => {
                return HostResult {
                    exception: Some(exception),
                    ..Default::default()
                }
            }
        };
        let resolve = capability.resolve;
        post_task(Box::new(move |runtime| {
            let _ = runtime.CallValue(
                &HostValue::JavaScriptFunction(resolve),
                &HostValue::default(),
                &[HostValue::Record(vec![("interrupted".into(), HostValue::Boolean(false))])],
            );
        }));
        value(capability.promise)
    }))
}
