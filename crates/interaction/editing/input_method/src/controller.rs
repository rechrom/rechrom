//! Translate widget IME packets to Blink InputMethodController operations.
use super::{IInputMethodEngine, ImeInputResult, InputMethodContext, InputMethodEvent};
use interaction_editing_core::core::editing::ime::{
    ime_text_span_vector_builder,
    input_method_controller::{
        ConfirmCompositionBehavior, InputMethodController, PlainTextRange, TypingContinuation,
    },
    local_input_method_controller::{ControllerForFrame, PageCompositionGeometry},
};
use interaction_input::host::input_event::{
    CompositionEvent, CompositionEventType, TextInputEvent, TextInputRange,
};

pub struct InputMethodEngine;

impl IInputMethodEngine for InputMethodEngine {
    fn Dispatch(
        &self,
        ctx: &InputMethodContext<'_>,
        event: InputMethodEvent<'_>,
    ) -> ImeInputResult {
        let state = ctx
            .dispatch
            .InputMethodState()
            .expect("native IME needs a bound controller");
        let controller = ControllerForFrame(ctx.dispatch, state);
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
        let Some(state) = ctx.dispatch.InputMethodState() else {
            return;
        };
        if state.has_composition.get() || editor.ime_typing.CurrentMarkerOwner().is_some() {
            ControllerForFrame(ctx.dispatch, state).WillChangeFocus(&ctx.geometry);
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
    let spans = ime_text_span_vector_builder::Build(&event.spans);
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
        target_node_id: controller.selection.RootEditableNodeId(),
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
                target_node_id: controller.selection.RootEditableNodeId(),
                default_prevented: !handled,
            };
        }
    }
    // WebFrameWidgetImpl::ImeCommitText: ImeTextSpanVectorBuilder::Build.
    let spans = ime_text_span_vector_builder::Build(&event.spans);
    let committed = controller.CommitText(
        &event.text.encode_utf16().collect::<Vec<_>>(),
        &spans,
        0,
        geometry,
    );
    ImeInputResult {
        target_node_id: controller.selection.RootEditableNodeId(),
        default_prevented: !committed,
    }
}
