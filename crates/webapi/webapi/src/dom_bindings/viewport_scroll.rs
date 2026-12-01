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
            let _ = self.ScrollViewport(
                request.relative,
                request.left,
                request.top,
                &*request.behavior,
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

    /// LocalDOMWindow::scrollX / scrollY (local_dom_window.cc): the layout
    /// viewport's offset on one axis. LocalDOMWindow updates style/layout
    /// before reading the layout viewport; the embedder returns current
    /// DOM-owned offsets, so writes in the same JavaScript turn compose
    /// before paint publication.
    pub(crate) fn ViewportScrollOffset(&mut self, axis_x: bool) -> f64 {
        let Some(read) = self.services.host.read_viewport_scroll.as_mut() else {
            return 0.0;
        };
        match read() {
            Some(state) => ViewportScrollOffset(&state, axis_x),
            None => 0.0,
        }
    }

    /// LocalDOMWindow::scrollTo / scrollBy's write, and the scrolling
    /// element's Element::scrollTo (ScrollFrameTo / ScrollFrameBy): `Err`
    /// carries the message of a request the viewport refuses.
    pub(crate) fn ScrollViewport(
        &mut self,
        relative: bool,
        left: Option<f64>,
        top: Option<f64>,
        behavior: &str,
    ) -> Result<(), String> {
        const NO_HOST: &str = "Viewport scrolling requires a connected host";
        let Some(read) = self.services.host.read_viewport_scroll.as_mut() else {
            return Err(NO_HOST.into());
        };
        let Some(state) = read() else {
            return Ok(());
        };
        let coordinate = |value: Option<f64>| {
            value.map_or(HostValue::Undefined(Default::default()), HostValue::Number)
        };
        let arguments = [
            HostValue::Boolean(relative),
            coordinate(left),
            coordinate(top),
            HostValue::String(behavior.into()),
        ];
        let (offset, behavior) = match ResolveViewportScroll(&state, &arguments) {
            Ok(resolved) => resolved,
            Err(ViewportScrollRefusal::InvalidRequest) => {
                return Err("Invalid viewport scroll request".into());
            }
            Err(ViewportScrollRefusal::Unsupported(message)) => {
                return if message.is_empty() { Ok(()) } else { Err(message.into()) };
            }
        };
        if let Some(write) = self.services.host.write_viewport_scroll.as_mut() {
            write(state.target_node_id, offset, behavior);
            return Ok(());
        }
        let Some(write) = self.services.host.write_scroll.as_mut() else {
            return Err(NO_HOST.into());
        };
        // This synchronous host call changes the native offset. Its existing
        // owner handles invalidation, coalesced scroll events and presentation.
        write(state.target_node_id, offset);
        Ok(())
    }
}

