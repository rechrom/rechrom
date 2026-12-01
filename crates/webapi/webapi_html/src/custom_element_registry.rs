//! CustomElementRegistry behind the generated `CustomElementRegistryImpl`
//! (idl/custom_element_registry.idl, element_definition_options.idl), the
//! script half of Blink's custom element definitions and the
//! [HTMLConstructor] (Chromium core/html/custom/custom_element_registry.cc,
//! custom_element_definition.cc, bindings/core/v8/
//! script_custom_element_definition.cc,
//! script_custom_element_definition_builder.cc and v8_html_constructor.cc
//! at 6c1d401f).
//!
//! The DOM engine owns the definitions, element states and reaction queues
//! (`dom::custom_elements`). The Window's one [`NativeCustomElementRegistry`]
//! (the `customElements` wrapper of the Window's store) keeps what is
//! script state: each definition's constructor and lifecycle callbacks
//! (ScriptCustomElementDefinition), the constructor map, the when-defined
//! promise resolvers and the construction stacks. Reactions run in
//! `custom_element_reactions`.

use crate::idl::{self, CustomElementRegistryImpl};
use dom::custom_elements::{
    CustomElementCallbacks, CustomElementDefinitionId, CustomElementDescriptor,
    CustomElementOptions, CustomElementRegistrationError, IsValidCustomElementName,
};
use dom::DOM;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostSymbol, HostValue, JavaScriptFunction, JavaScriptHostRuntime,
    JavaScriptPromiseCapability, JavaScriptUndefined,
};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult, ScriptException};

/// The lifecycle callbacks of one definition
/// (ScriptCustomElementDefinitionData): each the prototype's function, or
/// `None` when it was undefined.
#[derive(Default)]
pub struct ScriptCustomElementCallbacks {
    pub connected: Option<HostValue>,
    pub disconnected: Option<HostValue>,
    pub connected_move: Option<HostValue>,
    pub adopted: Option<HostValue>,
    pub attribute_changed: Option<HostValue>,
    pub form_associated: Option<HostValue>,
    pub form_reset: Option<HostValue>,
    pub form_disabled: Option<HostValue>,
    pub form_state_restore: Option<HostValue>,
    pub tool_fill: Option<HostValue>,
}

/// ScriptCustomElementDefinition: the constructor and the lifecycle
/// callbacks of DOM definition `id`.
pub struct ScriptCustomElementDefinition {
    pub id: CustomElementDefinitionId,
    pub constructor: JavaScriptFunction,
    pub callbacks: ScriptCustomElementCallbacks,
}

/// The Window's CustomElementRegistry (custom_element_registry.h beyond the
/// DOM's definitions): a native object of the Window's store.
#[derive(Default)]
pub struct NativeCustomElementRegistry {
    /// `element_definition_is_running_`.
    element_definition_is_running: Cell<bool>,
    /// `constructor_map_` with each definition's script half, by
    /// definition id.
    definitions: RefCell<Vec<Rc<ScriptCustomElementDefinition>>>,
    /// `when_defined_promise_map_`.
    when_defined: RefCell<HashMap<String, JavaScriptPromiseCapability>>,
    /// The construction stack of each definition
    /// (CustomElementConstructionStack, keyed by definition): the element
    /// node id being upgraded, `None` once its HTMLConstructor ran (the
    /// "already constructed" marker).
    construction_stacks: RefCell<HashMap<u64, Vec<Option<u64>>>>,
    /// The wrapper each upgrade's constructor returned, by element node id,
    /// until the host call that enqueued the upgrade answers: an element
    /// createElement just created is referenced only by that call (Blink's
    /// C++ return value keeps its wrapper; here the wrapper itself is the
    /// answer).
    constructed: RefCell<HashMap<u64, HostValue>>,
}

impl ScriptNativeObject for NativeCustomElementRegistry {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "CustomElementRegistry"
    }
}

impl NativeCustomElementRegistry {
    /// The script half of definition `id`.
    pub fn Definition(&self, id: CustomElementDefinitionId) -> Option<Rc<ScriptCustomElementDefinition>> {
        self.definitions
            .borrow()
            .iter()
            .find(|definition| definition.id == id)
            .cloned()
    }

    /// DefinitionForConstructor: the definition whose constructor is
    /// `constructor` (identity).
    pub fn DefinitionForConstructor(
        &self,
        constructor: &JavaScriptFunction,
    ) -> Option<Rc<ScriptCustomElementDefinition>> {
        self.definitions
            .borrow()
            .iter()
            .find(|definition| &definition.constructor == constructor)
            .cloned()
    }

    /// CustomElementConstructionStackScope: push `element` on definition
    /// `id`'s construction stack for the duration of the constructor call.
    pub fn PushConstruction(&self, id: CustomElementDefinitionId, element: u64) {
        self.construction_stacks
            .borrow_mut()
            .entry(id.0)
            .or_default()
            .push(Some(element));
    }

    /// Keep the wrapper `element`'s upgrade constructed.
    pub fn RememberConstructed(&self, element: u64, wrapper: HostValue) {
        self.constructed.borrow_mut().insert(element, wrapper);
    }

    /// The wrapper `element`'s upgrade constructed, if any.
    pub fn TakeConstructed(&self, element: u64) -> Option<HostValue> {
        self.constructed.borrow_mut().remove(&element)
    }

    /// Forget the constructed wrappers no caller took.
    pub fn ClearConstructed(&self) {
        self.constructed.borrow_mut().clear();
    }

    /// The end of a CustomElementConstructionStackScope.
    pub fn PopConstruction(&self, id: CustomElementDefinitionId) {
        if let Some(stack) = self.construction_stacks.borrow_mut().get_mut(&id.0) {
            stack.pop();
        }
    }
}

fn NotSupported(message: impl Into<String>) -> IDLException {
    IDLException::DOM("NotSupportedError", message)
}

fn Thrown(result: HostResult) -> IDLException {
    IDLException::Script(ScriptException {
        thrown: result.thrown,
        exception: result.exception,
    })
}

fn Failed(result: &HostResult) -> bool {
    result.thrown.is_some() || result.exception.is_some()
}

/// ThrowIfInvalidName (custom_element_registry.cc:62-71).
fn ThrowIfInvalidName(name: &str) -> IDLResult<()> {
    if IsValidCustomElementName(name) {
        return Ok(());
    }
    Err(IDLException::DOM(
        "SyntaxError",
        format!("\"{name}\" is not a valid custom element name"),
    ))
}

/// Resets `element_definition_is_running_` when the property reads end
/// (base::AutoReset).
struct DefinitionRunning<'a>(&'a Cell<bool>);
impl Drop for DefinitionRunning<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// What ScriptCustomElementDefinitionBuilder::RememberOriginalProperties
/// reads (script_custom_element_definition_builder.cc:63-237).
struct OriginalProperties {
    callbacks: ScriptCustomElementCallbacks,
    observed_attributes: Vec<String>,
    disabled_features: Vec<String>,
    form_associated: bool,
}

/// The receiver of one generated CustomElementRegistry member: the
/// Window's registry, the document whose DOM owns the definitions and the
/// current runtime (the property reads and the promise resolvers run
/// script).
pub struct CustomElementRegistryBinding<'a, 'r> {
    pub registry: &'a NativeCustomElementRegistry,
    pub document: &'a Rc<RefCell<DOM>>,
    pub runtime: &'a mut (dyn JavaScriptHostRuntime + 'r),
    /// The script value of node id `id` in the document's namespace.
    pub node_value: &'a dyn Fn(u64) -> HostValue,
}

impl CustomElementRegistryBinding<'_, '_> {
    fn NameIsDefined(&self, name: &str) -> Option<CustomElementDefinitionId> {
        let owner = self.document.borrow();
        owner
            .GetDocument()
            .CustomElementDefinitionForName(name)
            .map(|definition| definition.id)
    }

    /// Get(`object`, `name`), rethrowing.
    fn Get(&mut self, object: &HostValue, name: &str) -> IDLResult<HostValue> {
        let result = self.runtime.GetProperty(object, name);
        if Failed(&result) {
            return Err(Thrown(result));
        }
        Ok(result.value)
    }

    /// CallbackMethodRetriever::GetMethodOrUndefined
    /// (callback_method_retriever.cc:44-62).
    fn MethodOrUndefined(&mut self, prototype: &HostValue, name: &str) -> IDLResult<Option<HostValue>> {
        let value = self.Get(prototype, name)?;
        if self.runtime.IsUndefined(&value) {
            return Ok(None);
        }
        if !self.runtime.IsCallable(&value) {
            return Err(IDLException::TypeError(format!("\"{name}\" is not a function")));
        }
        Ok(Some(value))
    }

    /// NativeValueTraits<IDLSequence<IDLString>> of `value` (Web IDL
    /// 3.2.27: GetMethod(@@iterator), then the iterated values converted
    /// with ToString).
    fn StringSequence(&mut self, value: &HostValue) -> IDLResult<Vec<String>> {
        if !self.runtime.IsObject(value) {
            return Err(IDLException::TypeError(
                "The provided value cannot be converted to a sequence.".into(),
            ));
        }
        let symbol = self.runtime.WellKnownSymbol(HostSymbol::kIterator);
        let method = self.runtime.GetPropertyWithKey(value, &symbol);
        if Failed(&method) {
            return Err(Thrown(method));
        }
        if !self.runtime.IsCallable(&method.value) {
            return Err(IDLException::TypeError(
                "The object must have a callable @@iterator property.".into(),
            ));
        }
        let items = self.runtime.IterateSequence(value, &method.value);
        if Failed(&items) {
            return Err(Thrown(items));
        }
        let HostValue::Array(items) = items.value else {
            return Ok(Vec::new());
        };
        let mut strings = Vec::with_capacity(items.len());
        for item in &items {
            let text = self.runtime.ToString(item);
            if Failed(&text) {
                return Err(Thrown(text));
            }
            strings.push(match text.value {
                HostValue::String(text) => text,
                HostValue::String16(units) => String::from_utf16_lossy(&units),
                _ => String::new(),
            });
        }
        Ok(strings)
    }

    /// ScriptCustomElementDefinitionBuilder::RememberOriginalProperties
    /// (script_custom_element_definition_builder.cc:63-237).
    fn RememberOriginalProperties(
        &mut self,
        constructor: &JavaScriptFunction,
    ) -> IDLResult<OriginalProperties> {
        let constructor = HostValue::JavaScriptFunction(constructor.clone());
        // CallbackMethodRetriever::GetPrototypeObject
        // (callback_method_retriever.cc:22-42).
        let prototype = self.Get(&constructor, "prototype")?;
        if !self.runtime.IsObject(&prototype) {
            return Err(IDLException::TypeError("constructor prototype is not an object".into()));
        }
        let mut callbacks = ScriptCustomElementCallbacks {
            connected: self.MethodOrUndefined(&prototype, "connectedCallback")?,
            disconnected: self.MethodOrUndefined(&prototype, "disconnectedCallback")?,
            connected_move: self.MethodOrUndefined(&prototype, "connectedMoveCallback")?,
            adopted: self.MethodOrUndefined(&prototype, "adoptedCallback")?,
            attribute_changed: self.MethodOrUndefined(&prototype, "attributeChangedCallback")?,
            ..Default::default()
        };
        // Step 10.6: observedAttributes only with an attributeChangedCallback.
        let mut observed_attributes = Vec::new();
        if callbacks.attribute_changed.is_some() {
            let value = self.Get(&constructor, "observedAttributes")?;
            if !self.runtime.IsUndefined(&value) {
                observed_attributes = self.StringSequence(&value)?;
            }
        }
        let value = self.Get(&constructor, "disabledFeatures")?;
        let disabled_features = if self.runtime.IsUndefined(&value) {
            Vec::new()
        } else {
            self.StringSequence(&value)?
        };
        let value = self.Get(&constructor, "formAssociated")?;
        let form_associated = !self.runtime.IsUndefined(&value) && self.runtime.ToBoolean(&value);
        if form_associated {
            callbacks.form_associated = self.MethodOrUndefined(&prototype, "formAssociatedCallback")?;
            callbacks.form_reset = self.MethodOrUndefined(&prototype, "formResetCallback")?;
            callbacks.form_disabled = self.MethodOrUndefined(&prototype, "formDisabledCallback")?;
            callbacks.form_state_restore =
                self.MethodOrUndefined(&prototype, "formStateRestoreCallback")?;
            callbacks.tool_fill = self.MethodOrUndefined(&prototype, "toolFillCallback")?;
        }
        Ok(OriginalProperties {
            callbacks,
            observed_attributes,
            disabled_features,
            form_associated,
        })
    }

    /// The resolved promise of `constructor` (ToResolvedPromise).
    fn ResolvedPromise(&mut self, constructor: &JavaScriptFunction) -> IDLResult<HostValue> {
        let result = self
            .runtime
            .PromiseResolve(&HostValue::JavaScriptFunction(constructor.clone()));
        if Failed(&result) {
            return Err(Thrown(result));
        }
        Ok(result.value)
    }
}

// cpp: third_party/blink/renderer/core/html/custom/custom_element_registry.cc
impl CustomElementRegistryImpl for CustomElementRegistryBinding<'_, '_> {
    /// CustomElementRegistry::Create (scoped registries): not supported.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Err(NotSupported("Scoped custom element registries are not supported"))
    }

    /// CustomElementRegistry::define -> DefineInternal
    /// (custom_element_registry.cc:128-251).
    fn define(
        &mut self,
        name: DOMString,
        constructor: JavaScriptFunction,
        options: idl::ElementDefinitionOptions,
    ) -> IDLResult<()> {
        let name = name.ToText();
        // CheckConstructorIntrinsics
        // (script_custom_element_definition_builder.cc:38-46).
        if !self
            .runtime
            .IsConstructor(&HostValue::JavaScriptFunction(constructor.clone()))
        {
            return Err(IDLException::TypeError(
                "constructor argument is not a constructor".into(),
            ));
        }
        ThrowIfInvalidName(&name)?;
        if self.NameIsDefined(&name).is_some() {
            return Err(NotSupported(format!(
                "the name \"{name}\" has already been used with this registry"
            )));
        }
        // CheckConstructorNotRegistered (builder.cc:48-57).
        if self.registry.DefinitionForConstructor(&constructor).is_some() {
            return Err(NotSupported("this constructor has already been used with this registry"));
        }
        // Step 7: customized built-ins. ThrowIfValidName first; the DOM
        // engine has no customized built-in definitions, so any other
        // `extends` is refused (Blink would define it for that local name).
        if let Some(extends) = options.extends {
            let extends = extends.ToText();
            if IsValidCustomElementName(&extends) {
                return Err(NotSupported(format!("\"{extends}\" is a valid custom element name")));
            }
            return Err(NotSupported("Customized built-in elements are not supported"));
        }
        // Step 8.
        if self.registry.element_definition_is_running.get() {
            return Err(NotSupported("an element definition is already being processed"));
        }
        // Steps 9-10: RememberOriginalProperties with the running flag set.
        let properties = {
            self.registry.element_definition_is_running.set(true);
            let _running = DefinitionRunning(&self.registry.element_definition_is_running);
            self.RememberOriginalProperties(&constructor)?
        };
        if !self.runtime.CallbackContext().ContextIsValid() {
            return Ok(());
        }
        if properties.disabled_features.iter().any(|f| f == "shadow") {
            // The DOM engine has no disabled-shadow definitions yet.
            return Err(NotSupported("Disabled shadow definitions are not supported"));
        }
        let callbacks = &properties.callbacks;
        // Build, the name map, CollectCandidates and the upgrade reactions
        // (the DOM's registration enqueues them).
        let id = {
            let mut owner = self.document.borrow_mut();
            owner
                .GetDocumentMut()
                .RegisterCustomElementDefinitionWithOptions(
                    CustomElementDescriptor {
                        name: name.clone(),
                        local_name: name.clone(),
                    },
                    properties.observed_attributes.clone(),
                    CustomElementCallbacks {
                        connected: callbacks.connected.is_some(),
                        disconnected: callbacks.disconnected.is_some(),
                        connected_move: callbacks.connected_move.is_some(),
                        adopted: callbacks.adopted.is_some(),
                        attribute_changed: callbacks.attribute_changed.is_some(),
                        form_associated: callbacks.form_associated.is_some(),
                        form_disabled: callbacks.form_disabled.is_some(),
                        form_reset: callbacks.form_reset.is_some(),
                        form_state_restore: callbacks.form_state_restore.is_some(),
                    },
                    CustomElementOptions {
                        form_associated: properties.form_associated,
                        disable_internals: properties
                            .disabled_features
                            .iter()
                            .any(|f| f == "internals"),
                    },
                )
                .map_err(|error| match error {
                    CustomElementRegistrationError::InvalidName => IDLException::DOM(
                        "SyntaxError",
                        format!("\"{name}\" is not a valid custom element name"),
                    ),
                    CustomElementRegistrationError::DuplicateName => NotSupported(format!(
                        "the name \"{name}\" has already been used with this registry"
                    )),
                    CustomElementRegistrationError::CustomizedBuiltInUnsupported => {
                        NotSupported("Customized built-in elements are not supported")
                    }
                })?
        };
        // constructor_map_.insert.
        self.registry
            .definitions
            .borrow_mut()
            .push(Rc::new(ScriptCustomElementDefinition {
                id,
                constructor: constructor.clone(),
                callbacks: properties.callbacks,
            }));
        // Step 16: the when-defined promise, resolved after its entry is
        // erased (custom_element_registry.cc:240-248).
        let waiter = self.registry.when_defined.borrow_mut().remove(&name);
        if let Some(waiter) = waiter {
            let _ = self.runtime.Call(
                &waiter.resolve,
                &HostValue::Undefined(JavaScriptUndefined),
                &[HostValue::JavaScriptFunction(constructor)],
            );
        }
        Ok(())
    }

    /// CustomElementRegistry::get (custom_element_registry.cc:253-262):
    /// undefined without a definition.
    fn get(&mut self, name: DOMString) -> IDLResult<HostValue> {
        Ok(self
            .NameIsDefined(&name.ToText())
            .and_then(|id| self.registry.Definition(id))
            .map_or(HostValue::Undefined(JavaScriptUndefined), |definition| {
                HostValue::JavaScriptFunction(definition.constructor.clone())
            }))
    }

    /// CustomElementRegistry::getName (custom_element_registry.cc:264-275).
    fn getName(&mut self, constructor: JavaScriptFunction) -> IDLResult<Option<DOMString>> {
        let Some(definition) = self.registry.DefinitionForConstructor(&constructor) else {
            return Ok(None);
        };
        let owner = self.document.borrow();
        Ok(owner
            .GetDocument()
            .CustomElementDefinitionForId(definition.id)
            .map(|definition| DOMString::Text(definition.descriptor.name.clone())))
    }

    /// CustomElementRegistry::whenDefined (custom_element_registry.cc:
    /// 350-367).
    fn whenDefined(&mut self, name: DOMString) -> IDLResult<HostValue> {
        let name = name.ToText();
        ThrowIfInvalidName(&name)?;
        if let Some(definition) = self
            .NameIsDefined(&name)
            .and_then(|id| self.registry.Definition(id))
        {
            return self.ResolvedPromise(&definition.constructor);
        }
        if let Some(waiter) = self.registry.when_defined.borrow().get(&name) {
            return Ok(waiter.promise.clone());
        }
        let capability = self.runtime.NewPromiseCapability().map_err(|exception| {
            IDLException::Script(ScriptException {
                thrown: None,
                exception: Some(exception),
            })
        })?;
        let promise = capability.promise.clone();
        self.registry
            .when_defined
            .borrow_mut()
            .insert(name, capability);
        Ok(promise)
    }

    /// CustomElementRegistry::upgrade (custom_element_registry.cc:403-415):
    /// try to upgrade every shadow-including inclusive descendant of root.
    fn upgrade(&mut self, root: HostObjectRef) -> IDLResult<()> {
        let mut owner = self.document.borrow_mut();
        let document = owner.GetDocumentMut();
        let Some(node) = document.FindNodeById(root.id) else {
            return Err(IDLException::TypeError(
                "Failed to execute 'upgrade' on 'CustomElementRegistry': parameter 1 is not of type 'Node'.".into(),
            ));
        };
        document.EnqueueCustomElementUpgradeSubtree(node);
        Ok(())
    }

    /// CustomElementRegistry::initialize (custom_element_registry.cc:
    /// 421-456) for the Window's global registry: the only registry
    /// Rechrom has is the root's document's, so there is no scoped
    /// registry to set.
    fn initialize(&mut self, root: HostObjectRef) -> IDLResult<()> {
        let owner = self.document.borrow();
        if owner.GetDocument().FindNodeById(root.id).is_none() {
            return Err(IDLException::TypeError(
                "Failed to execute 'initialize' on 'CustomElementRegistry': parameter 1 is not of type 'Node'.".into(),
            ));
        }
        Ok(())
    }
}

/// Dispatch `member` of the generated CustomElementRegistry.
pub fn DispatchCustomElementRegistry(
    binding: &mut CustomElementRegistryBinding<'_, '_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    idl::DispatchCustomElementRegistry(binding, operation, member, arguments)
}

/// The members of CustomElementRegistry that carry [CEReactions].
pub fn HasCEReactions(member: &str) -> bool {
    matches!(member, "define" | "upgrade" | "initialize")
}

/// The [HTMLConstructor] of interface `interface` (the HTML local name
/// `tag`, empty for HTMLElement) called with `new_target`
/// (V8HTMLConstructor::HtmlConstructor, v8_html_constructor.cc:25-167).
/// `active_function` is the interface object itself; `interface_prototype`
/// the interface prototype object of this realm. The element comes from
/// the definition's construction stack (an upgrade) or, for `new`,
/// from `create_element` (CustomElementDefinition::
/// CreateElementForConstructor, custom_element_definition.cc:115-134):
/// a new element of the definition's local name, which `create_element`
/// marks custom.
pub fn HtmlConstructor(
    registry: &NativeCustomElementRegistry,
    document: &Rc<RefCell<DOM>>,
    runtime: &mut dyn JavaScriptHostRuntime,
    new_target: &HostValue,
    active_function: &HostValue,
    tag: &str,
    interface_prototype: &HostValue,
    node_value: &dyn Fn(u64) -> HostValue,
    create_element: &mut dyn FnMut(
        &mut dyn JavaScriptHostRuntime,
        CustomElementDefinitionId,
        &str,
    ) -> Result<u64, HostResult>,
) -> HostResult {
    use webapi_bindings::host_result::type_error;
    if !runtime.CallbackContext().ContextIsValid() {
        return HostResult::Failure(
            javascript::javascript_runtime::JavaScriptExceptionKind::kRuntimeError,
            "The context has been destroyed",
        );
    }
    // 2. NewTarget is the active function object.
    if runtime.IsSameObject(new_target, active_function) {
        return type_error("Illegal constructor");
    }
    // 3. The definition whose constructor is NewTarget.
    let HostValue::JavaScriptFunction(constructor) = new_target else {
        return type_error("Illegal constructor");
    };
    let Some(definition) = registry.DefinitionForConstructor(constructor) else {
        return type_error("Illegal constructor");
    };
    let (name, local_name) = {
        let owner = document.borrow();
        let Some(descriptor) = owner
            .GetDocument()
            .CustomElementDefinitionForId(definition.id)
            .map(|definition| definition.descriptor.clone())
        else {
            return type_error("Illegal constructor");
        };
        (descriptor.name, descriptor.local_name)
    };
    if local_name == name {
        // 4.1. An autonomous custom element's active function is
        // HTMLElement.
        if !tag.is_empty() {
            return type_error(
                "Illegal constructor: autonomous custom elements must extend HTMLElement",
            );
        }
    } else if local_name != tag {
        return type_error(
            "Illegal constructor: localName does not match the HTML element interface",
        );
    }
    // 6. Get(NewTarget, "prototype"), rethrowing.
    let prototype = runtime.GetProperty(new_target, "prototype");
    if Failed(&prototype) {
        return prototype;
    }
    // 7. A non-object prototype is the interface prototype of the realm.
    let prototype = if runtime.IsObject(&prototype.value) {
        prototype.value
    } else {
        interface_prototype.clone()
    };
    // 8-10. The element being upgraded (marking its entry constructed), or
    // a new element for `new`.
    let element = {
        let mut stacks = registry.construction_stacks.borrow_mut();
        match stacks.get_mut(&definition.id.0).and_then(|stack| stack.last_mut()) {
            Some(entry) => match entry.take() {
                Some(element) => Some(element),
                None => return type_error("This instance is already constructed"),
            },
            None => None,
        }
    };
    let element = match element {
        Some(element) => element,
        None => match create_element(runtime, definition.id, &local_name) {
            Ok(element) => element,
            Err(result) => return result,
        },
    };
    // 11. element.[[SetPrototypeOf]](prototype) runs in the Web IDL
    // runtime's constructHTMLElement on the element and prototype answered
    // here, with the realm's original Object.setPrototypeOf.
    HostResult {
        value: HostValue::Array(vec![node_value(element), prototype]),
        ..Default::default()
    }
}
