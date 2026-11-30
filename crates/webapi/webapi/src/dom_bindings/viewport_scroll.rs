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
