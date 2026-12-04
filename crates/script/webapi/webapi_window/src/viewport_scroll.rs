//! CSSOM View's Window branch (LocalDOMWindow::scrollX/Y, scrollTo, scrollBy
//! in core/frame/local_dom_window.cc at 6c1d401f) over a Page-supplied
//! viewport snapshot. Moved from
//! crates/script/webapi/webapi/src/dom_bindings/viewport_scroll.rs: this module owns
//! the conversion and source scroll semantics; the facade reads and writes
//! the viewport through the `ReadViewportScroll` / `WriteViewportScroll`
//! doors, and Page owns layout and mutation.

use crate::doors::{ViewportScrollBehavior, ViewportScrollState};
use foundation::gfx;
use foundation::LayoutOffset as Offset;
use javascript::javascript_runtime::HostValue;

/// scrollX / scrollY: the rounded layout-viewport offset in CSS pixels.
pub fn ViewportScrollOffset(state: &ViewportScrollState, axis_x: bool) -> f64 {
    let zoom = state.layout_zoom_factor as f32;
    let rounded = gfx::ToRoundedVector2d(&gfx::Vector2dF::new(
        state.offset.x as f32,
        state.offset.y as f32,
    ));
    (if axis_x {
        rounded.x() as f32
    } else {
        rounded.y() as f32
    } / zoom) as f64
}

/// Why a viewport scroll request is not performed.
pub enum ViewportScrollRefusal {
    /// The bootstrap passed arguments of the wrong shape (a TypeError).
    InvalidRequest,
    /// A source branch this translation does not implement yet; reported
    /// to the bootstrap as a message.
    Unsupported(&'static str),
}

/// scrollTo / scrollBy: `arguments` are `[relative, x, y, behavior]` as the
/// bootstrap passes them. Returns the clamped, rounded target offset in
/// LayoutZoomFactor coordinates and the resolved behavior.
pub fn ResolveViewportScroll(
    state: &ViewportScrollState,
    arguments: &[HostValue],
) -> Result<(Offset, ViewportScrollBehavior), ViewportScrollRefusal> {
    let zoom = state.layout_zoom_factor as f32;
    let [HostValue::Boolean(relative), x, y, HostValue::String(behavior)] = arguments else {
        return Err(ViewportScrollRefusal::InvalidRequest);
    };
    let unsupported = if state.snap {
        Some("Viewport scroll snapping is not implemented")
    } else {
        None
    };
    if let Some(message) = unsupported {
        return Err(ViewportScrollRefusal::Unsupported(message));
    }
    // LocalDOMWindow casts the unrestricted double to float before
    // ScrollableArea::NormalizeNonFiniteScroll. Float overflow also maps
    // to zero, not to the edge of the document.
    fn coordinate(value: &HostValue) -> Option<f32> {
        match value {
            HostValue::Number(value) => {
                Some(if value.is_finite() && value.abs() <= f32::MAX as f64 {
                    *value as f32
                } else {
                    0.0
                })
            }
            _ => None,
        }
    }
    // PaintLayerScrollableArea exposes minimum = -ScrollOrigin. Keep
    // source's offset -> position -> offset f32 operations: cancelling the
    // origin algebraically changes rounding near half pixels in RTL.
    let origin = gfx::Vector2dF::new(-state.minimum.x as f32, -state.minimum.y as f32);
    let axis = |value: &HostValue, current: f64, origin: f32| -> f32 {
        if *relative {
            let position = current as f32 + origin;
            let delta = coordinate(value).unwrap_or(0.0) * zoom;
            (position + delta) - origin
        } else {
            coordinate(value).map_or(current as f32, |value| value * zoom)
        }
    };
    let mut offset = gfx::Vector2dF::new(
        axis(x, state.offset.x, origin.x()),
        axis(y, state.offset.y, origin.y()),
    );
    // The absolute Window branch rounds before its origin round trip.
    if !*relative {
        let rounded = gfx::ToRoundedVector2d(&offset);
        offset = gfx::Vector2dF::new(
            (rounded.x() as f32 + origin.x()) - origin.x(),
            (rounded.y() as f32 + origin.y()) - origin.y(),
        );
    }
    let clamped = Offset {
        x: (offset.x() as f64).clamp(state.minimum.x, state.maximum.x),
        y: (offset.y() as f64).clamp(state.minimum.y, state.maximum.y),
    };
    // ScrollableArea::ScrollOffsetChanged rounds storage with Chromium
    // default FractionalScrollOffsets disabled, after clamping.
    let rounded = gfx::ToRoundedVector2d(&gfx::Vector2dF::new(clamped.x as f32, clamped.y as f32));
    let offset = Offset {
        x: rounded.x() as f64,
        y: rounded.y() as f64,
    };
    let behavior = if behavior == "smooth" || (behavior == "auto" && state.smooth_behavior) {
        ViewportScrollBehavior::Smooth
    } else {
        ViewportScrollBehavior::Instant
    };
    Ok((offset, behavior))
}

/// The Window branch's host call (`viewportScrollOffset` /
/// `viewportScroll` on the realm global, receiver 0): scrollX / scrollY and
/// scrollTo / scrollBy over the Page's viewport doors. `write_scroll` is
/// the element scroll door the write falls back to without a viewport
/// write door. `None` for another member.
pub fn CallViewportScroll(
    read: Option<&mut crate::doors::ReadViewportScroll>,
    write_viewport: Option<&mut crate::doors::WriteViewportScroll>,
    write_scroll: Option<&mut dyn FnMut(javascript::javascript_runtime::HostObjectId, Offset)>,
    receiver: javascript::javascript_runtime::HostObjectId,
    member: &str,
    arguments: &[HostValue],
) -> Option<javascript::javascript_runtime::HostResult> {
    use webapi_bindings::host_result::{type_error, value};
    if !matches!(member, "viewportScrollOffset" | "viewportScroll") {
        return None;
    }
    if receiver != 0 {
        return Some(type_error("Illegal invocation"));
    }
    let Some(read) = read else {
        return Some(if member == "viewportScrollOffset" {
            value(HostValue::Number(0.0))
        } else {
            value(HostValue::String(
                "Viewport scrolling requires a connected host".into(),
            ))
        });
    };
    // LocalDOMWindow updates style/layout before reading the layout
    // viewport. The embedder returns current DOM-owned offsets, so writes
    // in the same JavaScript turn compose before paint publication.
    let Some(state) = read() else {
        return Some(value(if member == "viewportScrollOffset" {
            HostValue::Number(0.0)
        } else {
            HostValue::String(String::new())
        }));
    };
    if member == "viewportScrollOffset" {
        let axis_x = matches!(arguments.first(), Some(HostValue::String(axis)) if axis == "x");
        return Some(value(HostValue::Number(ViewportScrollOffset(&state, axis_x))));
    }
    let (offset, behavior) = match ResolveViewportScroll(&state, arguments) {
        Ok(resolved) => resolved,
        Err(ViewportScrollRefusal::InvalidRequest) => {
            return Some(type_error("Invalid viewport scroll request"));
        }
        Err(ViewportScrollRefusal::Unsupported(message)) => {
            return Some(value(HostValue::String(message.into())));
        }
    };
    if let Some(write) = write_viewport {
        write(state.target_node_id, offset, behavior);
        return Some(value(HostValue::String(String::new())));
    }
    let Some(write) = write_scroll else {
        return Some(value(HostValue::String(
            "Viewport scrolling requires a connected host".into(),
        )));
    };
    // This synchronous host call changes the native offset. Its existing
    // owner handles invalidation, coalesced scroll events and presentation.
    write(state.target_node_id, offset);
    Some(value(HostValue::String(String::new())))
}
