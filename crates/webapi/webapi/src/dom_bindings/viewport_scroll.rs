//! Handoffs of CSSOM View scrolling: Element.scroll / scrollTo / scrollBy
//! to the DOM area (`webapi_dom::geometry_wrappers`) and the Window branch
//! to the Window area (`webapi_window::viewport_scroll`), each over the
//! `DOMBindingsHost` doors. Page owns layout and mutation.
use super::*;
use webapi_window::viewport_scroll::CallViewportScroll as WindowScroll;

pub use webapi_window::doors::{ViewportScrollBehavior, ViewportScrollState};

/// The element scroll door as the Window branch's fallback write.
fn ElementScrollDoor(
    write: Option<&mut webapi_dom::doors::WriteElementScroll>,
) -> Option<&mut dyn FnMut(HostObjectId, foundation::LayoutOffset)> {
    write.map(|write| &mut **write as &mut dyn FnMut(HostObjectId, foundation::LayoutOffset))
}

impl DOMJavaScriptBindings {
    pub(super) fn PrepareElementScroll(&mut self, receiver: HostObjectId, member: &str, arguments: &[HostValue]) -> Option<HostContinuation> {
        let store = self.window_store.clone();
        let host = &mut self.services.host;
        let (read, write) = (&mut host.read_viewport_scroll, &mut host.write_viewport_scroll);
        let mut viewport = |arguments: &[HostValue], fallback: Option<&mut webapi_dom::doors::WriteElementScroll>| {
            let _ = WindowScroll(read.as_mut(), write.as_mut(), ElementScrollDoor(fallback), 0, "viewportScroll", arguments);
        };
        webapi_dom::geometry_wrappers::PrepareElementScroll(&self.document, host.read_metric.as_mut(), host.write_scroll.as_mut(), &mut viewport, Rc::new(move |task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>| store.PostWindowTask(task)), receiver, member, arguments)
    }

    pub(super) fn CallViewportScroll(&mut self, receiver: HostObjectId, member: &str, arguments: &[HostValue]) -> Option<HostResult> {
        let host = &mut self.services.host;
        WindowScroll(host.read_viewport_scroll.as_mut(), host.write_viewport_scroll.as_mut(), ElementScrollDoor(host.write_scroll.as_mut()), receiver, member, arguments)
    }
}
