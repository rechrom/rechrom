//! CSSOM View's Window branch uses a Page-supplied viewport snapshot. The
//! conversion and source scroll semantics live in the Window area
//! (`webapi_window::viewport_scroll`); this glue reads and writes the
//! viewport through the `DOMBindingsHost` doors. Page owns layout and
//! mutation.
use super::*;
use webapi_window::viewport_scroll::{
    ResolveViewportScroll, ViewportScrollOffset, ViewportScrollRefusal,
};

pub use webapi_window::doors::{ViewportScrollBehavior, ViewportScrollState};

impl DOMJavaScriptBindings {
    /// Element.scroll / scrollTo / scrollBy (generated host members of
    /// Element): Element::scrollTo / scrollBy (element.cc:2899-2967) run
    /// the scroll now (`webapi_dom::geometry`; the scrolling element's is
    /// the viewport's, ScrollFrameTo / ScrollFrameBy through the viewport
    /// scroll door), and the continuation returns the
    /// ScrollPromiseResolver's promise, resolved with a ScrollResult
    /// {interrupted: false} in a task on the Window's host task queue
    /// (ResolvePromiseIfIdle: the programmatic scroll is not animated by
    /// these doors). A conversion error rejects the promise.
    pub(super) fn PrepareElementScroll(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        let request = webapi_dom::geometry::ReadElementScroll(member, arguments)?;
        let node = self.node(receiver)?;
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                let result = error.IntoHostResult();
                return Some(Box::new(move |_| result));
            }
        };
        let scrolling_element = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document.Node(document.Root()).Children().iter().copied().find(|&child| {
                document.Node(child).Type() == DOMNodeType::kElement
            }) == Some(node)
        };
        if scrolling_element {
            let coordinate = |value: Option<f64>| {
                value.map_or(HostValue::Undefined(Default::default()), HostValue::Number)
            };
            let _ = self.CallViewportScroll(
                0,
                "viewportScroll",
                &[
                    HostValue::Boolean(request.relative),
                    coordinate(request.left),
                    coordinate(request.top),
                    HostValue::String(request.behavior.into()),
                ],
            );
        } else {
            let host = &mut self.services.host;
            webapi_dom::geometry::ScrollElementBox(
                &self.document,
                receiver,
                node,
                &request,
                host.read_metric.as_mut(),
                host.write_scroll.as_mut(),
            );
        }
        let store = self.window_store.clone();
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
            store.PostWindowTask(Box::new(move |runtime| {
                let _ = runtime.CallValue(
                    &HostValue::JavaScriptFunction(resolve),
                    &HostValue::default(),
                    &[HostValue::Record(vec![(
                        "interrupted".into(),
                        HostValue::Boolean(false),
                    )])],
                );
            }));
            Self::value(capability.promise)
        }))
    }

    pub(super) fn CallViewportScroll(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        if !matches!(member, "viewportScrollOffset" | "viewportScroll") {
            return None;
        }
        if receiver != 0 {
            return Some(Self::type_error("Illegal invocation"));
        }
        let Some(read) = self.services.host.read_viewport_scroll.as_mut() else {
            return Some(if member == "viewportScrollOffset" {
                Self::value(HostValue::Number(0.0))
            } else {
                Self::value(HostValue::String(
                    "Viewport scrolling requires a connected host".into(),
                ))
            });
        };
        // LocalDOMWindow updates style/layout before reading the layout
        // viewport. The embedder returns current DOM-owned offsets, so writes
        // in the same JavaScript turn compose before paint publication.
        let Some(state) = read() else {
            return Some(Self::value(if member == "viewportScrollOffset" {
                HostValue::Number(0.0)
            } else {
                HostValue::String(String::new())
            }));
        };
        if member == "viewportScrollOffset" {
            let axis_x = matches!(arguments.first(), Some(HostValue::String(axis)) if axis == "x");
            return Some(Self::value(HostValue::Number(ViewportScrollOffset(
                &state, axis_x,
            ))));
        }
        let (offset, behavior) = match ResolveViewportScroll(&state, arguments) {
            Ok(resolved) => resolved,
            Err(ViewportScrollRefusal::InvalidRequest) => {
                return Some(Self::type_error("Invalid viewport scroll request"));
            }
            Err(ViewportScrollRefusal::Unsupported(message)) => {
                return Some(Self::value(HostValue::String(message.into())));
            }
        };
        if let Some(write) = self.services.host.write_viewport_scroll.as_mut() {
            write(state.target_node_id, offset, behavior);
            return Some(Self::value(HostValue::String(String::new())));
        }
        let Some(write) = self.services.host.write_scroll.as_mut() else {
            return Some(Self::value(HostValue::String(
                "Viewport scrolling requires a connected host".into(),
            )));
        };
        // This synchronous host call changes the native offset. Its existing
        // owner handles invalidation, coalesced scroll events and presentation.
        write(state.target_node_id, offset);
        Some(Self::value(HostValue::String(String::new())))
    }
}
