//! The child paint record an HTMLCanvasElement hands to drawElementImage and
//! the compositor: the element's cc record with its paint state and the
//! canvas/element identities. Moved unchanged from `draw_element_image.rs`
//! (modules/canvas/canvas2d/base_rendering_context_2d.cc:1348-1619) and
//! `drawn_element_order.rs` (html_canvas_element.h:393-399) so the record
//! publication below Canvas2D can name it; both modules re-export it.
use foundation::canvas_child_paint_state::CanvasChildPaintState;

/// Opaque canonical element identity, including its owning document arena.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CanvasElementIdentity(pub u128);

#[derive(Clone)]
pub struct CanvasChildPaintRecord<R: Clone> {
    pub paint_state: CanvasChildPaintState,
    pub record: R,
    pub canvas: CanvasElementIdentity,
    pub element: CanvasElementIdentity,
}
