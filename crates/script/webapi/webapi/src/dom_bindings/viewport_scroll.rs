//! Handoffs of CSSOM View scrolling: Element.scroll / scrollTo / scrollBy
//! to the DOM area (`webapi_dom::geometry_wrappers`) and the Window branch
//! to the Window area (`webapi_window::viewport_scroll`), each over the
//! `DOMBindingsHost` doors. Page owns layout and mutation.
use super::*;
use webapi_window::viewport_scroll::CallViewportScroll as WindowScroll;
use webapi_window::viewport_scroll::{
    ResolveViewportScroll, ViewportScrollOffset, ViewportScrollRefusal,
};

pub use webapi_window::doors::{ViewportScrollBehavior, ViewportScrollState};

/// The element scroll door as the Window branch's fallback write. The
/// Window area names the scrolling element by its wrapper id; the door
/// takes the wrapper's native `dom::Element`.
fn ElementScrollDoor<'a>(
    document: &'a RefCell<DOM>,
    write: Option<&'a mut webapi_dom::doors::WriteElementScroll>,
) -> Option<impl FnMut(HostObjectId, foundation::LayoutOffset) + 'a> {
    write.map(move |write| {
        move |receiver: HostObjectId, offset: foundation::LayoutOffset| {
            if let Some(element) = webapi_dom::geometry::ElementFor(document, receiver) {
                write(element, webapi_dom::doors::ElementScroll {
                    offset,
                    behavior: "instant",
                    relative: false,
                })
            }
        }
    })
}

impl DOMJavaScriptBindings {
    /// Element.scroll / scrollTo / scrollBy (generated host members of
    /// Element): Element::scrollTo / scrollBy (element.cc:2899-2967), run
    /// by the DOM area; the scrolling element's scroll is the viewport's
    /// (ScrollFrameTo / ScrollFrameBy through the Window area), and the
    /// ScrollPromiseResolver's promise resolves in a Window task.
    pub(super) fn PrepareElementScroll(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        let store = self.window_store.clone();
        let document: &RefCell<DOM> = &self.document;
        let host = &mut self.services.host;
        let (read, write) = (&mut host.read_viewport_scroll, &mut host.write_viewport_scroll);
        let mut viewport = |arguments: &[HostValue], fallback: Option<&mut webapi_dom::doors::WriteElementScroll>| {
            let mut fallback = ElementScrollDoor(document, fallback);
            let fallback = fallback
                .as_mut()
                .map(|write| write as &mut dyn FnMut(HostObjectId, foundation::LayoutOffset));
            let _ = WindowScroll(read.as_mut(), write.as_mut(), fallback, 0, "viewportScroll", arguments);
        };
        webapi_dom::geometry_wrappers::PrepareElementScroll(
            document,
            host.read_metric.as_mut(),
            host.write_scroll.as_mut(),
            &mut viewport,
            Rc::new(move |task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>| store.PostWindowTask(task)),
            receiver,
            member,
            arguments,
        )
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
        if let Some(element) = webapi_dom::geometry::ElementFor(&self.document, state.target_node_id) {
            write(element, webapi_dom::doors::ElementScroll {
                offset,
                behavior: match behavior {
                    ViewportScrollBehavior::Smooth => "smooth",
                    ViewportScrollBehavior::Instant => "instant",
                },
                relative,
            });
        }
        Ok(())
    }
}
