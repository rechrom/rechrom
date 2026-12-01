//! Routing of the generated CustomElementRegistry, the [HTMLConstructor]
//! and the custom element reactions (`webapi_html::custom_element_registry`,
//! `webapi_html::custom_element_reactions`): the Window registry's wrapper,
//! the [CEReactions] scopes' reaction invocation and the backup element
//! queue's microtask.
use super::*;
use webapi_html::custom_element_reactions::{InvokeReactions, ReactionValues};
use webapi_html::custom_element_registry::{
    CustomElementRegistryBinding, DispatchCustomElementRegistry, HasCEReactions,
    NativeCustomElementRegistry,
};

/// Runs the DOM's current element queue's reactions with the runtime
/// (CustomElementReactionStack::InvokeReactions).
pub(super) type ReactionInvoker = Rc<dyn Fn(&mut dyn JavaScriptHostRuntime)>;

impl DOMJavaScriptBindings {
    /// The Window's CustomElementRegistry.
    fn CustomElementRegistry(&self) -> Rc<NativeCustomElementRegistry> {
        self.window_store.CustomElementRegistry()
    }

    /// The script value of node id `id`: its wrapper in the runtime's
    /// current namespace, the one the Document's own members answer in
    /// (the reaction runs entered in this document's namespace).
    fn NodeValueFunction(&self) -> impl Fn(u64) -> HostValue + 'static {
        |id| HostValue::Object(HostObjectRef { id })
    }

    /// CustomElementReactionStack::InvokeReactions of this document's
    /// current element queue.
    pub(super) fn CustomElementReactionInvoker(&self) -> ReactionInvoker {
        let document = self.document.clone();
        let registry = self.CustomElementRegistry();
        let store = self.native_store.clone();
        let node_value = self.NodeValueFunction();
        Rc::new(move |runtime| {
            let state_value = |state| store.ElementInternalsStateValue(state);
            InvokeReactions(
                &document,
                &registry,
                runtime,
                &ReactionValues {
                    node_value: &node_value,
                    state_value: &state_value,
                },
            );
        })
    }

    /// The emitter a continuation applies a DOM mutation through.
    fn ContinuationEmitter(&self) -> ScopedDOMMutationEmitter {
        match self.scoped_emit_mutation.clone() {
            Some(emitter) => emitter,
            None => {
                let emitter = self.emit_mutation.clone();
                Rc::new(move |mutation: &DOMMutation, _: &mut dyn JavaScriptHostRuntime| {
                    (emitter.borrow_mut())(mutation);
                    Ok(())
                })
            }
        }
    }

    /// Enqueue the backup element queue's reactions on the Document's Agent
    /// (CustomElementReactionStack::EnqueueToBackupQueue: one microtask
    /// while the backup queue is being processed, custom_element_reaction_
    /// stack.cc:93-108). The microtask runs InvokeBackupQueue.
    pub fn ScheduleCustomElementBackupReactions(
        &mut self,
    ) -> Result<(), javascript::javascript_runtime::NativeMicrotaskEnqueueError> {
        {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            if self.custom_element_backup_queued.get()
                || document.HasActiveCustomElementReactionScope()
                || !document.HasPendingCustomElementBackupReactions()
            {
                return Ok(());
            }
        }
        let namespace = self
            .HostObjectNamespace()
            .expect("scripted Document namespace")
            .Downgrade();
        let queued = self.custom_element_backup_queued.clone();
        let registry = self.CustomElementRegistry();
        let invoke = self.CustomElementReactionInvoker();
        self.runtime_realm
            .Upgrade()
            .and_then(|realm| realm.NativeMicrotasks())
            .ok_or(javascript::javascript_runtime::NativeMicrotaskEnqueueError::RealmDestroyed)?
            .Enqueue(Box::new(move |runtime| {
                queued.set(false);
                let Some(namespace) = namespace.Upgrade() else {
                    return;
                };
                let runtime = runtime.expect("scripted Agent lends its current runtime");
                let _scope = runtime.EnterHostObjectNamespace(&namespace);
                invoke(runtime);
                registry.ClearConstructed();
            }))?;
        self.custom_element_backup_queued.set(true);
        Ok(())
    }

    /// Whether wrapper `receiver` is the Window's CustomElementRegistry.
    pub(super) fn IsCustomElementRegistry(&self, receiver: HostObjectId) -> bool {
        self.native_store
            .NativeFromValue::<NativeCustomElementRegistry>(&HostValue::Object(HostObjectRef {
                id: receiver,
            }))
            .is_some()
    }

    /// LocalDOMWindow::customElements (window.idl, a host member of the
    /// generated Window): the Window's one registry, whose wrapper the
    /// Window keeps.
    pub(super) fn PrepareCustomElementsGetter(&self) -> HostContinuation {
        let store = self.native_store.clone();
        Box::new(move |_| store.CustomElementRegistryValue())
    }

    /// The generated CustomElementRegistry's members (its constructor and
    /// operations on the Window's registry), with the runtime: define's
    /// property reads and whenDefined's promises run script, and the
    /// [CEReactions] members invoke the reactions they enqueue.
    pub(super) fn PrepareCustomElementRegistryMember(
        &self,
        call: &HostCall<'_>,
    ) -> Option<HostContinuation> {
        use webapi_bindings::wrapper_store::GeneratedCall;
        let (operation, member, arguments): (IDLOperation, &str, &[HostValue]) =
            match GeneratedCall::Read(call)? {
                GeneratedCall::Construct {
                    interface,
                    arguments,
                } if interface == "CustomElementRegistry" => {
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
                    let id = self.LocalHostObject(receiver)?;
                    if !self.IsCustomElementRegistry(id) {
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
                ("upgrade" | "initialize", 0) => self
                    .LocalHostObject(value)
                    .map_or_else(|| value.clone(), |id| HostValue::Object(HostObjectRef { id })),
                _ => value.clone(),
            })
            .collect();
        let member = member.to_owned();
        let registry = self.CustomElementRegistry();
        let document = self.document.clone();
        let node_value = self.NodeValueFunction();
        let reactions = HasCEReactions(&member).then(|| self.CustomElementReactionInvoker());
        Some(Box::new(move |runtime| {
            if reactions.is_some() {
                document
                    .borrow_mut()
                    .GetDocumentMut()
                    .PushCustomElementReactionScope();
            }
            let result = {
                let mut binding = CustomElementRegistryBinding {
                    registry: &registry,
                    document: &document,
                    runtime: &mut *runtime,
                    node_value: &node_value,
                };
                DispatchCustomElementRegistry(&mut binding, operation, &member, &arguments)
                    .unwrap_or_else(|| Self::type_error("Illegal invocation"))
            };
            if let Some(invoke) = reactions {
                invoke(runtime);
                registry.ClearConstructed();
                let popped = document
                    .borrow_mut()
                    .GetDocumentMut()
                    .PopCustomElementReactionScope();
                assert!(popped, "CEReactions scope must be drained before pop");
            }
            result
        }))
    }

    /// The [HTMLConstructor] (`constructHTMLElement` of the Web IDL
    /// runtime: `__htmlConstruct(newTarget, interface, tag)`), with the
    /// runtime. `new` of a defined custom element creates the element
    /// (CustomElementDefinition::CreateElementForConstructor) through this
    /// document's mutation emitter.
    pub(super) fn PrepareHTMLConstructor(&self, arguments: &[HostValue]) -> HostContinuation {
        let [new_target, active_function, HostValue::String(tag), ..] = arguments else {
            return Box::new(|_| Self::type_error("Illegal constructor"));
        };
        let new_target = new_target.clone();
        let active_function = active_function.clone();
        let tag = tag.clone();
        let registry = self.CustomElementRegistry();
        let document = self.document.clone();
        let node_value = self.NodeValueFunction();
        let emitter = self.ContinuationEmitter();
        let root_id = {
            let owner = self.document.borrow();
            owner.GetDocument().Node(owner.GetDocument().Root()).Id()
        };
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
                let mutation = {
                    let owner = create_document.borrow();
                    let d = owner.GetDocument();
                    match webapi_dom::document::CreateNode(
                        d,
                        d.Root(),
                        root_id,
                        "createElement",
                        &[HostValue::String(local_name.into())],
                    ) {
                        webapi_dom::operations::DOMOperation::Mutate { mutation, .. } => mutation,
                        webapi_dom::operations::DOMOperation::Done(result) => return Err(result),
                    }
                };
                let element = mutation.child_node_id;
                emitter(&mutation, runtime).map_err(|error| Self::type_error(error.message))?;
                let mut owner = create_document.borrow_mut();
                let d = owner.GetDocumentMut();
                let index = d
                    .FindNodeById(element)
                    .ok_or_else(|| Self::type_error("Illegal constructor"))?;
                // SetCustomElementDefinition: the new element is custom.
                if d.BeginCustomElementUpgrade(index, id) {
                    d.CompleteCustomElementUpgrade(index, id, true);
                }
                Ok(element)
            };
            webapi_html::custom_element_registry::HtmlConstructor(
                &registry,
                &document,
                runtime,
                &new_target,
                &active_function,
                &tag,
                &prototype.value,
                &node_value,
                &mut create,
            )
        })
    }
}
