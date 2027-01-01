//! DevTools' drag emulation for a protocol-driven drag on a Page without an
//! OS drag session (the headless host).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! content/browser/devtools/protocol/input_handler.cc
//! (InputHandler::StartDragging :1578-1619, InputHandler::DragEnded
//! :1621-1624, InputHandler::DragController :892-1135). When a mouse press
//! dispatched through Input.dispatchMouseEvent starts a drag and drag
//! interception is off, RenderWidgetHostImpl::StartDragging
//! (render_widget_host_impl.cc:3120-3128) lets DevTools intercept it: the
//! protocol's following mouse moves become DragTargetDragEnter / DragOver on
//! the Page, and its release becomes DragTargetDrop then DragSourceEndedAt
//! (dragend). Those mouse events never reach the page, which ignores input
//! anyway while it is dragging (WebFrameWidgetImpl::HandleInputEvent,
//! web_frame_widget_impl.cc:3473-3479).
//!
//! The headless host receives all its mouse input through the protocol, so
//! the page's press without a release is DragController's `initial_state_`.
use browser::page::Page;
use interaction::embedder::drag::SystemDragRequest;
use interaction::input_events::{EventModifiers, MouseEvent, MouseEventType};
use interaction::mutation::{DragOperation, DragTargetAction};
use std::{cell::{Cell, RefCell}, io, time::Instant};

#[derive(Clone, Copy)]
struct ProtocolMouseMove {
    position: (f32, f32),
    modifiers: i32,
    observed_at: Instant,
}

/// DragController::DragState (input_handler.cc:892-900).
struct DragState {
    request: SystemDragRequest,
    entered: bool,
    pos: (f32, f32),
    operation: DragOperation,
}

/// InputHandler::DragController (input_handler.cc:907-1135).
#[derive(Default)]
pub(crate) struct DragController {
    // The Page can synchronously call StartSystemDrag while handling input.
    // Interception never borrows the ongoing drag across a Page callback.
    pressed: Cell<bool>,
    started: Cell<Option<SystemDragRequest>>,
    initial_move: Cell<Option<ProtocolMouseMove>>,
    drag_state: RefCell<Option<DragState>>,
}

/// WebInputEvent::Modifiers (web_input_event.h): the key and button bits the
/// drag target receives with each update.
fn WebModifiers(modifiers: EventModifiers, buttons: u16) -> i32 {
    const SHIFT: i32 = 1 << 0;
    const CONTROL: i32 = 1 << 1;
    const ALT: i32 = 1 << 2;
    const META: i32 = 1 << 3;
    const LEFT_BUTTON_DOWN: i32 = 1 << 6;
    const MIDDLE_BUTTON_DOWN: i32 = 1 << 7;
    const RIGHT_BUTTON_DOWN: i32 = 1 << 8;
    let mut bits = 0;
    for (on, bit) in [
        (modifiers.shift, SHIFT),
        (modifiers.control, CONTROL),
        (modifiers.alt, ALT),
        (modifiers.meta, META),
        (buttons & 1 != 0, LEFT_BUTTON_DOWN),
        (buttons & 4 != 0, MIDDLE_BUTTON_DOWN),
        (buttons & 2 != 0, RIGHT_BUTTON_DOWN),
    ] {
        if on {
            bits |= bit;
        }
    }
    bits
}

impl DragController {
    /// InputHandler::StartDragging (input_handler.cc:1583-1590).
    pub fn Intercept(&self, request: SystemDragRequest) -> bool {
        if !self.pressed.get() {
            return false;
        }
        self.started.set(Some(request));
        true
    }

    /// DragController::StartDragging (input_handler.cc:1001-1017), run once
    /// the Page turn that intercepted the drag has returned: enter the Page
    /// as drag target at the move that started the drag.
    pub fn StartInterceptedDrag(&self, page: &mut Page) -> io::Result<()> {
        let Some(request) = self.started.take() else {
            return Ok(());
        };
        let Some(initial) = self.initial_move.take() else {
            // CancelDragging without a drag target (:1019-1026): only
            // DragSourceSystemDragEnded, which a DragSourceEndedAt with no
            // operation also runs; the source still gets its dragend.
            let pointer_id = request.pointer_id;
            return page.EndSystemDrag(pointer_id, None, None, Instant::now(), DragOperation::None);
        };
        self.drag_state.replace(Some(DragState {
            request,
            entered: false,
            pos: initial.position,
            operation: DragOperation::None,
        }));
        self.UpdateDragging(page, initial)
    }

    /// DragController::HandleMouseEvent (input_handler.cc:912-981). Returns
    /// whether the drag consumed the protocol mouse event.
    pub fn HandleMouseEvent(
        &self,
        page: &mut Page,
        event: &MouseEvent,
        observed_at: Instant,
    ) -> io::Result<bool> {
        let protocol_move = ProtocolMouseMove {
            position: (event.position.x as f32, event.position.y as f32),
            modifiers: WebModifiers(event.modifiers, event.buttons),
            observed_at,
        };
        if self.drag_state.borrow().is_none() {
            match event.r#type {
                MouseEventType::kMove => {
                    if self.pressed.get() {
                        self.initial_move.set(Some(protocol_move));
                    }
                }
                MouseEventType::kDown => {
                    self.pressed.set(true);
                    self.initial_move.set(None);
                }
                MouseEventType::kUp => {
                    self.pressed.set(false);
                    self.initial_move.set(None);
                }
                _ => {}
            }
            return Ok(false);
        }
        match event.r#type {
            MouseEventType::kMove => {
                self.UpdateDragging(page, protocol_move)?;
                Ok(true)
            }
            MouseEventType::kUp => {
                self.EndDragging(page, protocol_move)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// DragController::UpdateDragging / EnsureDraggingEntered / DragUpdated
    /// (input_handler.cc:983-999, 1034-1073).
    fn UpdateDragging(&self, page: &mut Page, event: ProtocolMouseMove) -> io::Result<()> {
        let mut drag = self.drag_state.borrow_mut();
        let Some(state) = drag.as_mut() else {
            return Ok(());
        };
        state.pos = event.position;
        let source_operations = state.request.source_operations;
        if !state.entered {
            page.TargetSystemDrag(
                DragTargetAction::Enter {
                    data: std::sync::Arc::new(state.request.data.clone()),
                    source_operations,
                },
                state.pos,
                None,
                event.modifiers,
                event.observed_at,
            )?;
            state.entered = true;
        }
        let updated = page.TargetSystemDrag(
            DragTargetAction::Update { source_operations },
            state.pos,
            None,
            event.modifiers,
            event.observed_at,
        )?;
        state.operation = updated.operation;
        Ok(())
    }

    /// DragController::EndDragging / EndDraggingWithRenderWidgetHostAtPoint
    /// (input_handler.cc:1075-1135): drop at the last drag position, then end
    /// the source with the operation the last DragOver negotiated. Ending the
    /// drag runs InputHandler::DragEnded, which also clears initial_state_.
    fn EndDragging(&self, page: &mut Page, event: ProtocolMouseMove) -> io::Result<()> {
        let Some(state) = self.drag_state.take() else {
            return Ok(());
        };
        self.initial_move.set(None);
        self.pressed.set(false);
        if state.entered {
            page.TargetSystemDrag(
                DragTargetAction::Drop {
                    operation: state.operation,
                },
                state.pos,
                None,
                event.modifiers,
                event.observed_at,
            )?;
        }
        page.EndSystemDrag(
            state.request.pointer_id,
            Some(state.pos),
            None,
            event.observed_at,
            state.operation,
        )
    }
}
