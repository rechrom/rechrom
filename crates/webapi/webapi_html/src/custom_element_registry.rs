//! CustomElementRegistry behind the generated `CustomElementRegistryImpl`
//! (idl/custom_element_registry.idl, element_definition_options.idl;
//! Chromium core/html/custom/custom_element_registry.cc at 6c1d401f).
//!
//! The DOM engine owns the definitions, element states and reaction queues
//! (`dom::custom_elements`); this module runs CustomElementRegistry::
//! DefineInternal's checks in Blink's order over them. What is script
//! state stays in the realm: the constructor and lifecycle callback handles
//! of each definition (CustomElementDefinition's V8 values), the
//! constructor -> definition map, ScriptCustomElementDefinitionBuilder's
//! property reads (which run author getters) and the whenDefined promise
//! resolvers. The facade implements them as [`CustomElementScriptRegistry`]
//! over the bootstrap's handle tables.
//!
//! Prepared, not routed: window_webidl.js's CustomElementRegistry class
//! still answers `customElements` through the `__ce*` host members.
//! [CEReactions] (the reaction scope around define / upgrade / initialize)
//! is the facade's, as for every generated [CEReactions] member.

use crate::idl::{self, CustomElementRegistryImpl};
use dom::custom_elements::{
    CustomElementCallbacks, CustomElementDefinitionId, CustomElementDescriptor,
    CustomElementOptions, CustomElementRegistrationError, IsValidCustomElementName,
};
use dom::DOM;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptUndefined,
};
use std::{cell::Cell, cell::RefCell, rc::Rc};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

/// The script-observable definition properties
/// ScriptCustomElementDefinitionBuilder::RememberOriginalProperties reads
/// (script_custom_element_definition_builder.cc): which lifecycle
/// callbacks the prototype has, observedAttributes, disabledFeatures and
/// formAssociated.
pub struct ScriptCustomElementProperties {
    pub callbacks: CustomElementCallbacks,
    pub observed_attributes: Vec<String>,
    pub disabled_features: Vec<String>,
    pub form_associated: bool,
}

/// The realm half of the registry, implemented by the facade.
pub trait CustomElementScriptRegistry {
    /// CheckConstructorIntrinsics: whether `constructor` is a constructor
    /// (IsConstructor).
    fn IsConstructor(&self, constructor: &JavaScriptFunction) -> bool;
    /// `constructor_map_` (CheckConstructorNotRegistered, getName).
    fn DefinitionForConstructor(&self, constructor: &JavaScriptFunction) -> Option<CustomElementDefinitionId>;
    /// RememberOriginalProperties: reads `constructor.prototype`, its
    /// lifecycle callbacks, observedAttributes, disabledFeatures and
    /// formAssociated (author code may throw: the exception is returned).
    fn RememberOriginalProperties(
        &self,
        constructor: &JavaScriptFunction,
    ) -> IDLResult<ScriptCustomElementProperties>;
    /// Build: retain the constructor and callback handles of definition
    /// `id` and map the constructor to it.
    fn RetainDefinition(&self, id: CustomElementDefinitionId, constructor: &JavaScriptFunction);
    /// GetConstructorForScript of definition `id`.
    fn Constructor(&self, id: CustomElementDefinitionId) -> Option<JavaScriptFunction>;
    /// ExecutionContext validity after the property reads (DefineInternal:
    /// a detached frame aborts silently).
    fn ContextIsValid(&self) -> bool;
    /// ToResolvedPromise(constructor) in the current realm.
    fn ResolvedPromise(&self, constructor: &JavaScriptFunction) -> IDLResult<HostValue>;
    /// `when_defined_promise_map_`: the pending promise for `name`, created
    /// with its resolver on first request.
    fn WhenDefinedPromise(&self, name: &str) -> IDLResult<HostValue>;
    /// Resolve and forget the pending promise for `name`, if any.
    fn ResolveWhenDefined(&self, name: &str, constructor: &JavaScriptFunction);
}

/// The Window's CustomElementRegistry native state (custom_element_registry.h
/// beyond the DOM's definitions).
#[derive(Default)]
pub struct CustomElementRegistry {
    /// `element_definition_is_running_`.
    element_definition_is_running: Cell<bool>,
}

/// The receiver of one generated CustomElementRegistry member.
pub struct CustomElementRegistryBinding<'a> {
    pub registry: &'a CustomElementRegistry,
    pub document: &'a Rc<RefCell<DOM>>,
    pub script: &'a dyn CustomElementScriptRegistry,
}

fn NotSupported(message: impl Into<String>) -> IDLException {
    IDLException::DOM("NotSupportedError", message)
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

impl CustomElementRegistryBinding<'_> {
    fn NameIsDefined(&self, name: &str) -> Option<CustomElementDefinitionId> {
        let owner = self.document.borrow();
        owner
            .GetDocument()
            .CustomElementDefinitionForName(name)
            .map(|definition| definition.id)
    }
}

// cpp: third_party/blink/renderer/core/html/custom/custom_element_registry.cc
impl CustomElementRegistryImpl for CustomElementRegistryBinding<'_> {
    /// CustomElementRegistry::Create (scoped registries): not supported.
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        Err(NotSupported("Scoped custom element registries are not supported"))
    }

    /// CustomElementRegistry::define -> DefineInternal
    /// (custom_element_registry.cc:128-265).
    fn define(
        &mut self,
        name: DOMString,
        constructor: JavaScriptFunction,
        options: idl::ElementDefinitionOptions,
    ) -> IDLResult<()> {
        let name = name.ToText();
        // CheckConstructorIntrinsics.
        if !self.script.IsConstructor(&constructor) {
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
        // CheckConstructorNotRegistered.
        if self.script.DefinitionForConstructor(&constructor).is_some() {
            return Err(NotSupported("this constructor has already been used with this registry"));
        }
        // Step 7: customized built-ins. ThrowIfValidName first; the DOM
        // engine has no customized built-in definitions, so any other
        // `extends` is refused (Blink would check HtmlElementTypeForTag and
        // define it for that local name).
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
            self.script.RememberOriginalProperties(&constructor)?
        };
        if !self.script.ContextIsValid() {
            return Ok(());
        }
        if properties.disabled_features.iter().any(|f| f == "shadow") {
            // The DOM engine has no disabled-shadow definitions yet (the
            // bootstrap refuses them the same way).
            return Err(NotSupported("Disabled shadow definitions are not supported"));
        }
        // Build, the name and constructor maps, CollectCandidates and the
        // upgrade reactions (the DOM's registration enqueues them).
        let id = {
            let mut owner = self.document.borrow_mut();
            owner
                .GetDocumentMut()
                .RegisterCustomElementDefinitionWithOptions(
                    CustomElementDescriptor {
                        name: name.clone(),
                        local_name: name.clone(),
                    },
                    properties.observed_attributes,
                    properties.callbacks,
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
        self.script.RetainDefinition(id, &constructor);
        // Step 16: the when-defined promise.
        self.script.ResolveWhenDefined(&name, &constructor);
        Ok(())
    }

    /// CustomElementRegistry::get (custom_element_registry.cc:267-276):
    /// undefined without a definition.
    fn get(&mut self, name: DOMString) -> IDLResult<HostValue> {
        Ok(self
            .NameIsDefined(&name.ToText())
            .and_then(|id| self.script.Constructor(id))
            .map_or(HostValue::Undefined(JavaScriptUndefined), HostValue::JavaScriptFunction))
    }

    /// CustomElementRegistry::getName (custom_element_registry.cc:278-290).
    fn getName(&mut self, constructor: JavaScriptFunction) -> IDLResult<Option<DOMString>> {
        let Some(id) = self.script.DefinitionForConstructor(&constructor) else {
            return Ok(None);
        };
        let owner = self.document.borrow();
        Ok(owner
            .GetDocument()
            .CustomElementDefinitionForId(id)
            .map(|definition| DOMString::Text(definition.descriptor.name.clone())))
    }

    /// CustomElementRegistry::whenDefined (custom_element_registry.cc:
    /// 359-378).
    fn whenDefined(&mut self, name: DOMString) -> IDLResult<HostValue> {
        let name = name.ToText();
        ThrowIfInvalidName(&name)?;
        if let Some(constructor) = self
            .NameIsDefined(&name)
            .and_then(|id| self.script.Constructor(id))
        {
            return self.script.ResolvedPromise(&constructor);
        }
        self.script.WhenDefinedPromise(&name)
    }

    /// CustomElementRegistry::upgrade (custom_element_registry.cc:407-419):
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
    /// 425-460) for the Window's global registry: the only registry Rechrom
    /// has is the root's document's, so the NotSupportedError branch never
    /// applies and there is no scoped registry to set.
    fn initialize(&mut self, _root: HostObjectRef) -> IDLResult<()> {
        Ok(())
    }
}

/// Dispatch `member` of the generated CustomElementRegistry.
pub fn DispatchCustomElementRegistry(
    binding: &mut CustomElementRegistryBinding<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    idl::DispatchCustomElementRegistry(binding, operation, member, arguments)
}
