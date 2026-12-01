//! The routing of the generated CustomElementRegistry, the [HTMLConstructor]
//! and the custom element reactions (`custom_element_registry`,
//! `custom_element_reactions`) for one realm: the [CEReactions] scopes'
//! reaction invocation, the backup element queue's microtask, the registry
//! members' continuations and `new` of a defined custom element.
//!
//! [`CustomElementsArea`] is the realm's state of these objects, lent by the
//! facade: the live Document owner, the Window's registry and the store's
//! ElementInternals value projection.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dom::dom_mutation::DOMMutation;
use dom::element_internals::ElementInternalsValue;
use dom::DOM;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectRef, HostResult, HostValue, JavaScriptHostObjectNamespace,
    JavaScriptHostRuntime, NativeMicrotaskEnqueueError, WeakJavaScriptRealm,
};
use webapi_bindings::host_result::type_error;
use webapi_bindings::idl::IDLOperation;
use webapi_bindings::wrapper_store::{GeneratedCall, NativeObjectStore};

use crate::custom_element_reactions::{InvokeReactions, ReactionValues};
use crate::custom_element_registry::{
    CustomElementRegistryBinding, DispatchCustomElementRegistry, HasCEReactions,
    NativeCustomElementRegistry,
};

/// Runs the DOM's current element queue's reactions with the runtime
/// (CustomElementReactionStack::InvokeReactions).
pub type ReactionInvoker = Rc<dyn Fn(&mut dyn JavaScriptHostRuntime)>;

/// Applies one DOM mutation from a continuation (the realm's scoped
/// emitter: it may reenter script).
pub type ContinuationEmitter =
    Rc<dyn Fn(&DOMMutation, &mut dyn JavaScriptHostRuntime) -> Result<(), dom::error::DOMException>>;

/// Document.createElement's mutation for `local_name` (the DOM area's
/// CreateNode on the document root, lent by the facade), or the exception
/// it raises.
pub type CreateElementMutation = Rc<dyn Fn(&str) -> Result<DOMMutation, HostResult>>;

/// The script value of node id `id`: its wrapper in the runtime's current
/// namespace, the one the Document's own members answer in (the reaction
/// runs entered in this document's namespace).
fn NodeValue(id: u64) -> HostValue {
    HostValue::Object(HostObjectRef { id })
}

/// Whether wrapper `receiver` of `store` is the Window's
/// CustomElementRegistry.
pub fn IsCustomElementRegistry(store: &impl NativeObjectStore<Native = dyn ScriptNativeObject>, receiver: u64) -> bool {
    store.ScriptObject(receiver).is_some_and(|object| {
        let object: Rc<dyn std::any::Any> = object;
        object.downcast::<NativeCustomElementRegistry>().is_ok()
    })
}

/// The realm's custom element state, lent for one host call.
pub struct CustomElementsArea<'a> {
    pub document: &'a Rc<RefCell<DOM>>,
    /// The Window's CustomElementRegistry.
    pub registry: Rc<NativeCustomElementRegistry>,
    /// ElementInternals' form / state values as script values.
    pub state_value: Rc<dyn Fn(ElementInternalsValue) -> HostValue>,
}

impl CustomElementsArea<'_> {
    /// CustomElementReactionStack::InvokeReactions of this document's
    /// current element queue.
    pub fn ReactionInvoker(&self) -> ReactionInvoker {
        let document = self.document.clone();
        let registry = self.registry.clone();
        let state_value = self.state_value.clone();
        Rc::new(move |runtime| {
            let state_value = |state| state_value(state);
            InvokeReactions(
                &document,
                &registry,
                runtime,
                &ReactionValues {
                    node_value: &NodeValue,
                    state_value: &state_value,
                },
            );
        })
    }

    /// Enqueue the backup element queue's reactions on the Document's Agent
    /// (CustomElementReactionStack::EnqueueToBackupQueue: one microtask
    /// while the backup queue is being processed, custom_element_reaction_
    /// stack.cc:93-108). The microtask runs InvokeBackupQueue in the
    /// realm's host-object namespace `namespace`; `queued` is set while it
    /// is queued.
    pub fn ScheduleBackupReactions(
        &self,
        queued: &Rc<Cell<bool>>,
        namespace: Option<JavaScriptHostObjectNamespace>,
        realm: &WeakJavaScriptRealm,
    ) -> Result<(), NativeMicrotaskEnqueueError> {
        {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            if queued.get()
                || document.HasActiveCustomElementReactionScope()
                || !document.HasPendingCustomElementBackupReactions()
            {
                return Ok(());
            }
        }
        let namespace = namespace.expect("scripted Document namespace").Downgrade();
        let microtask_queued = queued.clone();
        let registry = self.registry.clone();
        let invoke = self.ReactionInvoker();
        realm
            .Upgrade()
            .and_then(|realm| realm.NativeMicrotasks())
            .ok_or(NativeMicrotaskEnqueueError::RealmDestroyed)?
            .Enqueue(Box::new(move |runtime| {
                microtask_queued.set(false);
                let Some(namespace) = namespace.Upgrade() else {
                    return;
                };
                let runtime = runtime.expect("scripted Agent lends its current runtime");
                let _scope = runtime.EnterHostObjectNamespace(&namespace);
                invoke(runtime);
                registry.ClearConstructed();
            }))?;
        queued.set(true);
        Ok(())
    }

    /// The generated CustomElementRegistry's members (its constructor and
    /// operations on the Window's registry), with the runtime: define's
    /// property reads and whenDefined's promises run script, and the
    /// [CEReactions] members invoke the reactions they enqueue. `local`
    /// reads a value's local wrapper id; `is_registry` checks the receiver.
    pub fn PrepareRegistryMember(
        &self,
        call: &HostCall<'_>,
        local: &dyn Fn(&HostValue) -> Option<u64>,
        is_registry: &dyn Fn(u64) -> bool,
    ) -> Option<HostContinuation> {
        let (operation, member, arguments): (IDLOperation, &str, &[HostValue]) = match GeneratedCall::Read(call)? {
            GeneratedCall::Construct { interface, arguments } if interface == "CustomElementRegistry" => {
                (IDLOperation::Construct, "constructor", arguments)
            }
            GeneratedCall::Operation {
                receiver,
                member,
                arguments,
            } if matches!(
                member,
                "define" | "get" | "getName" | "whenDefined" | "upgrade" | "initialize"
            ) =>
            {
                let id = local(receiver)?;
                if !is_registry(id) {
                    return None;
                }
                (IDLOperation::Call, member, arguments)
            }
            _ => return None,
        };
        // upgrade / initialize take a Node of this document's namespace.
        let arguments: Vec<HostValue> = arguments
            .iter()
            .enumerate()
            .map(|(index, value)| match (member, index) {
                ("upgrade" | "initialize", 0) => {
                    local(value).map_or_else(|| value.clone(), |id| HostValue::Object(HostObjectRef { id }))
                }
                _ => value.clone(),
            })
            .collect();
        let member = member.to_owned();
        let registry = self.registry.clone();
        let document = self.document.clone();
        let reactions = HasCEReactions(&member).then(|| self.ReactionInvoker());
        Some(Box::new(move |runtime| {
            if reactions.is_some() {
                document.borrow_mut().GetDocumentMut().PushCustomElementReactionScope();
            }
            let result = {
                let mut binding = CustomElementRegistryBinding {
                    registry: &registry,
                    document: &document,
                    runtime: &mut *runtime,
                    node_value: &NodeValue,
                };
                DispatchCustomElementRegistry(&mut binding, operation, &member, &arguments)
                    .unwrap_or_else(|| type_error("Illegal invocation"))
            };
            if let Some(invoke) = reactions {
                invoke(runtime);
                registry.ClearConstructed();
                let popped = document.borrow_mut().GetDocumentMut().PopCustomElementReactionScope();
                assert!(popped, "CEReactions scope must be drained before pop");
            }
            result
        }))
    }

    /// The [HTMLConstructor] (`constructHTMLElement` of the Web IDL
    /// runtime: `__htmlConstruct(newTarget, interface, tag)`), with the
    /// runtime. `new` of a defined custom element creates the element
    /// (CustomElementDefinition::CreateElementForConstructor): the
    /// createElement mutation `create_element` records, applied through
    /// `emitter`.
    pub fn PrepareHTMLConstructor(
        &self,
        arguments: &[HostValue],
        emitter: ContinuationEmitter,
        create_element: CreateElementMutation,
    ) -> HostContinuation {
        let [new_target, active_function, HostValue::String(tag), ..] = arguments else {
            return Box::new(|_| type_error("Illegal constructor"));
        };
        let new_target = new_target.clone();
        let active_function = active_function.clone();
        let tag = tag.clone();
        let registry = self.registry.clone();
        let document = self.document.clone();
        Box::new(move |runtime| {
            let prototype = runtime.GetProperty(&active_function, "prototype");
            if prototype.thrown.is_some() || prototype.exception.is_some() {
                return prototype;
            }
            let create_document = document.clone();
            let mut create = |runtime: &mut dyn JavaScriptHostRuntime,
                              id: dom::custom_elements::CustomElementDefinitionId,
                              local_name: &str|
             -> Result<u64, HostResult> {
                let mutation = create_element(local_name)?;
                let element = mutation.child_node_id;
                emitter(&mutation, runtime).map_err(|error| type_error(error.message))?;
                let mut owner = create_document.borrow_mut();
                let d = owner.GetDocumentMut();
                let index = d.FindNodeById(element).ok_or_else(|| type_error("Illegal constructor"))?;
                // SetCustomElementDefinition: the new element is custom.
                if d.BeginCustomElementUpgrade(index, id) {
                    d.CompleteCustomElementUpgrade(index, id, true);
                }
                Ok(element)
            };
            crate::custom_element_registry::HtmlConstructor(
                &registry,
                &document,
                runtime,
                &new_target,
                &active_function,
                &tag,
                &prototype.value,
                &NodeValue,
                &mut create,
            )
        })
    }
}
