//! Custom element reactions: CustomElementReactionStack::InvokeReactions
//! over the DOM's element queues (Chromium core/html/custom/
//! custom_element_reaction_stack.cc:47-58, custom_element_definition.cc
//! Upgrade:210-260 and bindings/core/v8/script_custom_element_definition.cc
//! RunConstructor / Run*Callback:122-300 at 6c1d401f).
//!
//! The DOM engine owns the reaction queues and element states
//! (`dom::custom_elements`); the definitions' constructors and callbacks
//! are the Window registry's (`custom_element_registry`). Exceptions the
//! reactions throw are reported, never rethrown (the reaction stack has no
//! caller to rethrow to).

use crate::custom_element_registry::NativeCustomElementRegistry;
use dom::custom_elements::{CustomElementDefinitionId, CustomElementReaction};
use dom::element_internals::ElementInternalsValue;
use dom::DOM;
use javascript::javascript_runtime::{
    HostResult, HostValue, JavaScriptExceptionKind, JavaScriptHostRuntime, JavaScriptNull,
};
use std::cell::RefCell;
use std::rc::Rc;

/// What a reaction needs besides the DOM and the registry: the script value
/// of a node id in the document's namespace, and a restored form state's
/// script value (the FormData entry value of the Window's store).
pub struct ReactionValues<'a> {
    pub node_value: &'a dyn Fn(u64) -> HostValue,
    pub state_value: &'a dyn Fn(ElementInternalsValue) -> HostValue,
}

/// V8ScriptRunner::ReportException of what `result` threw.
fn ReportFailure(runtime: &mut dyn JavaScriptHostRuntime, result: HostResult) {
    if let Some(thrown) = result.thrown {
        let _ = runtime.ReportException(&thrown);
    } else if let Some(exception) = result.exception {
        let error = runtime.NewError(exception.kind, &exception.message);
        let _ = runtime.ReportException(&error);
    }
}

fn Failed(result: &HostResult) -> bool {
    result.thrown.is_some() || result.exception.is_some()
}

/// CustomElementReactionStack::InvokeReactions of the DOM's current
/// element queue: the innermost [CEReactions] scope's, or the backup
/// element queue when no scope is open (InvokeBackupQueue). Reactions
/// enqueued while one runs join the same queue.
pub fn InvokeReactions(
    document: &Rc<RefCell<DOM>>,
    registry: &NativeCustomElementRegistry,
    runtime: &mut dyn JavaScriptHostRuntime,
    values: &ReactionValues<'_>,
) {
    loop {
        let next = {
            let mut owner = document.borrow_mut();
            let d = owner.GetDocumentMut();
            d.PopCustomElementReaction()
                .map(|reaction| {
                    let element = d.Node(reaction.Element()).Id();
                    (reaction, element)
                })
        };
        let Some((reaction, element)) = next else {
            return;
        };
        match reaction {
            CustomElementReaction::Upgrade { element: index, id } => {
                Upgrade(document, registry, runtime, values, index, element, id);
            }
            reaction => RunCallback(document, registry, runtime, values, reaction, element),
        }
    }
}

/// CustomElementDefinition::Upgrade (custom_element_definition.cc:210-260)
/// with ScriptCustomElementDefinition::RunConstructor
/// (script_custom_element_definition.cc:122-165): the DOM sets the state
/// and enqueues the attribute / connected reactions
/// (BeginCustomElementUpgrade), the constructor runs with the element on
/// the definition's construction stack, and the DOM records the outcome.
fn Upgrade(
    document: &Rc<RefCell<DOM>>,
    registry: &NativeCustomElementRegistry,
    runtime: &mut dyn JavaScriptHostRuntime,
    values: &ReactionValues<'_>,
    index: usize,
    element: u64,
    id: CustomElementDefinitionId,
) {
    let began = document
        .borrow_mut()
        .GetDocumentMut()
        .BeginCustomElementUpgrade(index, id);
    if !began {
        return;
    }
    let succeeded = match registry.Definition(id) {
        Some(definition) if runtime.CallbackContext().ContextIsValid() => {
            let constructor = HostValue::JavaScriptFunction(definition.constructor.clone());
            // CustomElementConstructionStackScope around CallConstructor.
            registry.PushConstruction(id, element);
            let result = runtime.Construct(&constructor, &[], &constructor);
            registry.PopConstruction(id);
            if Failed(&result) {
                ReportFailure(runtime, result);
                false
            } else if !runtime.IsSameObject(&result.value, &(values.node_value)(element)) {
                // script_custom_element_definition.cc:151-161.
                let error = runtime.NewError(
                    JavaScriptExceptionKind::kTypeError,
                    "custom element constructors must call super() first and must not return a different object",
                );
                let _ = runtime.ReportException(&error);
                false
            } else {
                registry.RememberConstructed(element, result.value);
                true
            }
        }
        _ => false,
    };
    // A failed upgrade leaves the state "failed" and clears the element's
    // reaction queue (CustomElementReactionStack::ClearQueue).
    document
        .borrow_mut()
        .GetDocumentMut()
        .CompleteCustomElementUpgrade(index, id, succeeded);
    dom::attribute_lifecycle::DrainAttributeLifecycle(document);
}

/// ScriptCustomElementDefinition::Run*Callback
/// (script_custom_element_definition.cc:221-300): the callback with the
/// element as `this`; an exception is reported.
fn RunCallback(
    document: &Rc<RefCell<DOM>>,
    registry: &NativeCustomElementRegistry,
    runtime: &mut dyn JavaScriptHostRuntime,
    values: &ReactionValues<'_>,
    reaction: CustomElementReaction,
    element: u64,
) {
    let null = || HostValue::Null(JavaScriptNull);
    let text = |value: Option<String>| value.map_or_else(null, HostValue::String);
    let id = match &reaction {
        CustomElementReaction::Upgrade { id, .. }
        | CustomElementReaction::AttributeChanged { id, .. }
        | CustomElementReaction::Connected { id, .. }
        | CustomElementReaction::Disconnected { id, .. }
        | CustomElementReaction::FormAssociated { id, .. }
        | CustomElementReaction::FormDisabled { id, .. }
        | CustomElementReaction::FormReset { id, .. }
        | CustomElementReaction::FormStateRestore { id, .. } => *id,
    };
    let Some(definition) = registry.Definition(id) else {
        return;
    };
    let callbacks = &definition.callbacks;
    let (callback, arguments) = match reaction {
        CustomElementReaction::Connected { .. } => (&callbacks.connected, Vec::new()),
        CustomElementReaction::Disconnected { .. } => (&callbacks.disconnected, Vec::new()),
        CustomElementReaction::AttributeChanged {
            name,
            old_value,
            new_value,
            namespace,
            ..
        } => (
            &callbacks.attribute_changed,
            vec![HostValue::String(name), text(old_value), text(new_value), text(namespace)],
        ),
        CustomElementReaction::FormAssociated { form, .. } => {
            let form = form.map(|form| document.borrow().GetDocument().Node(form).Id());
            (
                &callbacks.form_associated,
                vec![form.map_or_else(null, |form| (values.node_value)(form))],
            )
        }
        CustomElementReaction::FormDisabled { disabled, .. } => {
            (&callbacks.form_disabled, vec![HostValue::Boolean(disabled)])
        }
        CustomElementReaction::FormReset { .. } => (&callbacks.form_reset, Vec::new()),
        CustomElementReaction::FormStateRestore { state, .. } => (
            &callbacks.form_state_restore,
            vec![(values.state_value)(state), HostValue::String("restore".into())],
        ),
        CustomElementReaction::Upgrade { .. } => return,
    };
    let Some(callback) = callback else {
        return;
    };
    let result = runtime.CallValue(callback, &(values.node_value)(element), &arguments);
    if Failed(&result) {
        ReportFailure(runtime, result);
    }
}
