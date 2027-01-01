//! Translate widget IME packets to Blink InputMethodController operations.
use super::{
    controller::{ConfirmCompositionBehavior, InputMethodController, TypingContinuation},
    frame::{ControllerForFrame, PageCompositionGeometry},
    InputMethodEngine,
};
use super::{IInputMethodEngine, ImeInputResult, InputMethodContext, InputMethodEvent};
use interaction_editing_core::core::editing::plain_text_range::PlainTextRange;
use interaction_input::host::input_event::{
    CompositionEvent, CompositionEventType, TextInputEvent, TextInputRange,
};

impl InputMethodEngine {
    /// Explicit cancellation follows input_method_controller.cc:966-1007.
    /// An ordinary empty end packet still finishes composition.
    pub fn CancelComposition(&self, ctx: &InputMethodContext<'_>) {
        let state = ctx.session.state.borrow().clone();
        if let Some(state) = state {
            ControllerForFrame(ctx.dispatch, state, self.markers.as_ref())
                .CancelComposition(&ctx.geometry);
        }
    }
}

impl IInputMethodEngine for InputMethodEngine {
    fn Dispatch(
        &self,
        ctx: &InputMethodContext<'_>,
        event: InputMethodEvent<'_>,
    ) -> ImeInputResult {
        let controller =
            ControllerForFrame(ctx.dispatch, ctx.session.State(), self.markers.as_ref());
        match event {
            InputMethodEvent::Composition(event) => Composition(&controller, event, &ctx.geometry),
            InputMethodEvent::TextInput(event) => TextInput(&controller, event, &ctx.geometry),
        }
    }

    fn WillChangeFocus(&self, ctx: &InputMethodContext<'_>) {
        // input_method_controller.cc:2051-2060. An unused editor has
        // neither composition nor suggestion markers to remove.
        let Some(editor) = ctx.dispatch.ExistingEditingOwners() else {
            return;
        };
        let composing = ctx
            .session
            .state
            .borrow()
            .as_ref()
            .is_some_and(|state| state.has_composition.get());
        if composing || editor.ime_typing.CurrentMarkerOwner().is_some() {
            ControllerForFrame(ctx.dispatch, ctx.session.State(), self.markers.as_ref())
                .WillChangeFocus(&ctx.geometry);
        }
    }
}

/// Native preedit notifications enter the source SetComposition transaction.
// Source: input_method_controller.cc:1009-1192.
fn Composition(
    controller: &InputMethodController<'_>,
    event: &CompositionEvent,
    geometry: &PageCompositionGeometry<'_>,
) -> ImeInputResult {
    let text = event.data.encode_utf16().collect::<Vec<_>>();
    // WebFrameWidgetImpl::ImeSetComposition / ImeCommitText:
    // ImeTextSpanVectorBuilder::Build(ime_text_spans).
    let spans = composition_markers::Build(&event.spans);
    match event.r#type {
        // SetComposition emits compositionstart with the original selected text
        // immediately before its first nonempty update, as Blink does.
        CompositionEventType::kStart => {}
        CompositionEventType::kUpdate => {
            let (start, end) = event.selection.unwrap_or((text.len(), text.len()));
            controller.SetComposition(
                &text,
                &spans,
                i32::try_from(start).unwrap_or(i32::MAX),
                i32::try_from(end).unwrap_or(i32::MAX),
                geometry,
            );
        }
        CompositionEventType::kEnd => {
            if text.is_empty() {
                controller
                    .FinishComposingText(ConfirmCompositionBehavior::kDoNotKeepSelection, geometry);
            } else {
                controller.CommitText(&text, &spans, 0, geometry);
            }
        }
    }
    ImeInputResult {
        target_node_id: controller.RootEditableNodeId(),
        default_prevented: false,
    }
}

/// Native committed text shares the same retained composition owner as preedit.
// Source: input_method_controller.cc:694-717,892-964.
fn TextInput(
    controller: &InputMethodController<'_>,
    event: &TextInputEvent,
    geometry: &PageCompositionGeometry<'_>,
) -> ImeInputResult {
    // FrameWidgetInputHandler::SetEditableSelectionOffsets and the replacement
    // range of WebFrameWidgetImpl::ImeCommitText share the focused editor.
    if let Some(range) = &event.range {
        let (range, select_only) = match range {
            TextInputRange::Select(offsets) => (offsets, true),
            TextInputRange::Replace(offsets) => (offsets, false),
        };
        let selected = i32::try_from(range.start)
            .ok()
            .zip(i32::try_from(range.end).ok())
            .is_some_and(|(start, end)| {
                start <= end
                    && controller.SetEditableSelectionOffsets(
                        PlainTextRange { start, end },
                        TypingContinuation::kEnd,
                    )
            });
        if !selected || select_only || event.text.is_empty() {
            let handled = selected && (select_only || controller.DeleteSelection(geometry));
            return ImeInputResult {
                target_node_id: controller.RootEditableNodeId(),
                default_prevented: !handled,
            };
        }
    }
    // WebFrameWidgetImpl::ImeCommitText: ImeTextSpanVectorBuilder::Build.
    let spans = composition_markers::Build(&event.spans);
    let committed = controller.CommitText(
        &event.text.encode_utf16().collect::<Vec<_>>(),
        &spans,
        0,
        geometry,
    );
    ImeInputResult {
        target_node_id: controller.RootEditableNodeId(),
        default_prevented: !committed,
    }
}
