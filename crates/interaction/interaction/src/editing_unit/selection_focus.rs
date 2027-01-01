//! Interaction supplies the live frame services used by selection.
//! Ownership of the Document transaction stays in the editing branch.

use crate::engine::components::{
    CaretBoundsQuery, ISelectionFocus, SelectionChange, SelectionChangeContext, SelectionFocusContext,
};
use crate::frame::{FrameUnits, Interaction};
use crate::interaction_contract::{InteractionEffect, InteractionOutput};
use crate::ownership::InteractionDocument;
use crate::InteractionFrameId;
use interaction_editing::{
    core::editing::local_frame_selection::{FrameSelectionHost, PageFrameSelection},
    FrameSelectionValue, ISelectionFrameClient, SelectionBinding, SelectionEngine,
};
use interaction_focus::core::page::focus_controller::FocusEventDispatch;
use std::rc::Rc;

pub(crate) fn Bind(
    engine: &SelectionEngine,
    ctx: SelectionFocusContext<'_>,
) -> Rc<dyn ISelectionFocus> {
    let frame = ctx.attached.frame;
    let units = &frame.units;
    let services = ctx.attached.services;
    let binding = SelectionBinding {
        traversal: units.HitTestTraversal(),
        frame: services.Binding(ctx.attached.id),
        chrome: services.chrome.clone(),
        scheduler: services.scheduler.clone(),
        editing: services.editing.clone(),
        markup: ctx
            .attached
            .markup_host
            .expect("native selection needs the editing markup host")
            .clone(),
        state: units.state.clone(),
        actions: ctx.actions,
        client: Rc::downgrade(units) as std::rc::Weak<dyn ISelectionFrameClient>,
    };
    units.editing.BindSelection(engine, binding)
}

impl FrameUnits {
    fn SelectionFrame(&self, frame: InteractionFrameId) -> Option<Interaction<'static>> {
        let frames = self.focus.PageFrames().upgrade()?;
        let frames = frames.borrow();
        frames
            .iter()
            .find(|(id, _)| *id == frame)
            .map(|(_, frame)| frame.clone())
    }
}

impl ISelectionFrameClient for FrameUnits {
    fn CaretBounds(
        &self,
        source: &PageFrameSelection,
        query: CaretBoundsQuery<'_>,
    ) -> Option<gfx::Rect> {
        if !self.editing.IsCurrentSelection(source) {
            return None;
        }
        self.components.selection.as_ref()?.CaretBounds(source, query)
    }

    fn AbsoluteSelectionBounds(&self, source: &PageFrameSelection) -> Option<gfx::Rect> {
        // The lifecycle update before ComputeRectToScroll can replace the
        // Document. Never ask the replacement for the previous range.
        if !self.editing.IsCurrentSelection(source) {
            return None;
        }
        self.QuerySelectionBounds()
    }

    fn NotifySelectionController(&self, source: &PageFrameSelection, value: &FrameSelectionValue) {
        let Some(engine) = &self.components.selection else {
            return;
        };
        // A focus listener may have replaced the Document on this frame.
        // A stale notification must never change the new drag state.
        if self.editing.IsCurrentSelection(source) {
            engine.NotifySelectionController(
                self.event_handling.source_input.SelectionController(),
                value,
            );
        }
    }

    fn NotifyEditor(&self, source: &PageFrameSelection, change: SelectionChange) {
        let Some(engine) = &self.components.editing else {
            return;
        };
        // A previous Document can finish dispatch after a reentrant bind.
        if !self.editing.IsCurrentSelection(source) {
            return;
        }
        engine.SelectionChanged(
            &SelectionChangeContext {
                id: source.Host().Frame(),
                document: source.DocumentOwner(),
                editing: &self.editing,
            },
            change,
        );
    }

    fn PageOverlapLimit(&self) -> Option<u32> {
        self.event_handling
            .Page()
            .preferences
            .scroll
            .page_overlap_limit
    }

    fn SmartReplaceUsesMacCharacterSets(&self) -> bool {
        self.event_handling
            .Page()
            .preferences
            .keyboard
            .smart_replace_character_sets
    }

    fn FrameDocument(&self, frame: InteractionFrameId) -> Option<InteractionDocument> {
        let target = self.SelectionFrame(frame)?.FocusDocumentEventTarget()?;
        Some(target.document.clone())
    }

    fn SelectFrameOwner(&self, frame: InteractionFrameId, element: dom::Node) {
        if let Some(selection) = self
            .SelectionFrame(frame)
            .and_then(|frame| frame.FrameSelectionOwner())
        {
            selection.SelectFrameOwnerElement(element);
        }
    }

    fn CurrentEvents(self: Rc<Self>) -> Option<Rc<dyn FocusEventDispatch>> {
        Some(
            Interaction::ForFrameUnits(self)
                .FocusDocumentEventTarget()?
                .FocusEvents(),
        )
    }

    fn DocumentEvents(&self, identity: u128) -> Option<Rc<dyn FocusEventDispatch>> {
        Some(
            crate::focus_unit::PageDocumentEvents(&self.focus.PageFrames(), identity)?
                .FocusEvents(),
        )
    }

    fn UpdatePasswordCapsLockIndicator(
        &self,
        focused: Option<u64>,
        active: bool,
        host: &FrameSelectionHost,
    ) {
        crate::event_handling_unit::keyboard_event_manager::UpdatePasswordCapsLockIndicator(
            focused, active, host,
        )
        .unwrap_or_else(|port| panic!("required keyboard port: {port}"));
    }

    fn SetPointerCursor(&self) {
        self.event_handling
            .Page()
            .hit_testing
            .SetCursor(crate::cursor::Cursor::default());
    }

    fn ScheduleSelectionchange(&self, target: u64) {
        (self.emit)(InteractionOutput::Effect(
            InteractionEffect::ScheduleSelectionchange { target },
        ));
    }

    fn DidChangeInitialScrollState(&self) {
        let client = self.local_frame_client.borrow().clone();
        if let Some(client) = client {
            client.DidChangeInitialScrollState();
        }
    }

    fn PostInternalDefaultTask(self: Rc<Self>, task: Box<dyn FnOnce()>) -> std::io::Result<()> {
        Interaction::ForFrameUnits(self)
            .PostCancellableTask(
                crate::frame_host::FrameTaskType::InternalDefault,
                task,
                std::time::Duration::ZERO,
            )
            .map(|_| ())
    }

    fn NotifyAccessibility(
        &self,
        document: u128,
        notification: interaction_output::ControlAccessibilityNotification,
    ) {
        let output = self.output.borrow().clone();
        if let Some(output) = output {
            output.Emit(interaction_output::ChromeEffect::ControlAccessibility {
                document,
                notification,
            });
        }
    }
}
