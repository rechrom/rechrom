//! The scoped mutations of a script host call: the DOM mutations a
//! mutating host member emits (in order) are captured under the bindings
//! borrow and emitted to Page by the continuation, after every host and document
//! borrow is released, inside the [CEReactions] scope
//! (custom_element_reaction_stack.cc CEReactionsScope: push, invoke the
//! element queue's reactions, pop) when custom elements are defined. The
//! emission errors of the DOM operations that throw are converted here.
use super::*;

impl DOMJavaScriptBindings {
    /// The continuation that emits `member`'s mutation, or `None` when the
    /// call emits none (or needs no scope).
    pub(super) fn PrepareScopedMutation(
        &mut self,
        call: &HostCall<'_>,
        member: &str,
    ) -> Option<HostContinuation> {
        let custom_elements_active = self
            .document
            .borrow()
            .GetDocument()
            .HasCustomElementDefinitions();
        // CEReactions is an attribute of the selected IDL accessor, not of the
        // general host setter bridge (checked/indeterminate/data have no scope):
        // the setter member function's own registration entry.
        let has_reaction_scope = member != "__domAttributeSet"
            || webapi_bindings::binding_member::BindingMemberRef::Of(call)
                .is_some_and(|binding| binding.CEReactions());
        let reactions = (custom_elements_active && has_reaction_scope)
            .then(|| self.CustomElementReactionInvoker());
        let custom_elements = self.window_store.CustomElementRegistry();
        let emitter = match self.scoped_emit_mutation.clone() {
            Some(emitter) => emitter,
            None if reactions.is_some() => {
                let emitter = self.emit_mutation.clone();
                Rc::new(
                    move |mutation: &DOMMutation, _: &mut dyn JavaScriptHostRuntime| {
                        (emitter.borrow_mut())(mutation);
                        Ok(())
                    },
                )
            }
            None => return None,
        };
        let emits = match call.operation {
            HostOperation::kSet => matches!(
                member,
                "checked"
                    | "files"
                    | "textContent"
                    | "data"
                    | "nodeValue"
                    | "innerHTML"
                    | "value"
                    | "id"
                    | "className"
            ),
            HostOperation::kCall => matches!(
                member,
                "__domAttributeSet"
                    | "createHTMLDocument"
                    | "parseFromString"
                    | "cloneNode"
                    | "importNode"
                    | "adoptNode"
                    | "createElement"
                    | "createElementNS"
                    | "createTextNode"
                    | "createComment"
                    | "createDocumentFragment"
                    | "attachShadow"
                    | "appendChild"
                    | "insertBefore"
                    | "removeChild"
                    | "replaceChild"
                    | "append"
                    | "prepend"
                    | "replaceChildren"
                    | "before"
                    | "after"
                    | "replaceWith"
                    | "normalize"
                    | "remove"
                    | "toggleAttribute"
                    | "removeAttributeNS"
                    | "appendData"
                    | "insertData"
                    | "deleteData"
                    | "replaceData"
                    | NAMED_SETTER
                    | NAMED_DELETER
                    | "setAttribute"
                    | "setAttributeNS"
                    | "removeAttribute"
                    | "togglePopover"
                    | "assign"
                    | "showModal"
                    | "close"
                    | "showPopover"
                    | "hidePopover"
                    | "requestFullscreen"
                    | "exitFullscreen"
            ),
            _ => false,
        };
        if !emits {
            return None;
        }
        // Each of these source Set/Call branches checks arguments, constructs
        // its mutations (usually one; Document::setTitle builds the title
        // element's creation, insertion and text), emits them, then returns
        // a value independent of the DOM.
        // Reuse that exact argument/return-value logic; no tree mutation or
        // connected-subtree preparation occurs under the bindings borrow.
        let original = std::mem::replace(
            &mut self.emit_mutation,
            self.capturing_emit_mutation.clone(),
        );
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.Invoke(call)));
        self.emit_mutation = original;
        // Empty the reused slot before any unwind resumes.
        let mutations = std::mem::take(&mut *self.captured_mutation.borrow_mut());
        let result = result.unwrap_or_else(|error| std::panic::resume_unwind(error));
        let catches_errors = matches!(
            member,
            "attachShadow"
                | "adoptNode"
                | "appendChild"
                | "insertBefore"
                | "removeChild"
                | "replaceChild"
                | "append"
                | "prepend"
                | "replaceChildren"
                | "before"
                | "after"
                | "replaceWith"
                | "normalize"
                | "remove"
                | "requestFullscreen"
                | "exitFullscreen"
                | "showModal"
                | "close"
                | "showPopover"
                | "hidePopover"
                | "togglePopover"
        );
        let popup_method = matches!(
            member,
            "showModal" | "close" | "showPopover" | "hidePopover" | "togglePopover"
        );
        let document = self.document.clone();
        let member_name = member.to_owned();
        Some(Box::new(move |runtime| {
            if reactions.is_some() {
                document
                    .borrow_mut()
                    .GetDocumentMut()
                    .PushCustomElementReactionScope();
            }
            let mut outcome = result;
            // Document::CreateElementForBinding with a definition and the
            // synchronous custom elements flag unset: the new element's
            // upgrade reaction (custom_element_definition.cc:200-208), which
            // this [CEReactions] scope invokes before createElement returns.
            let created = matches!(member_name.as_str(), "createElement" | "createElementNS")
                .then(|| mutations.first().map(|mutation| mutation.child_node_id))
                .flatten();
            // Each captured mutation runs through the Document's mutation
            // path in emission order, the next only after the previous one
            // completed (Document::setTitle: create, insert, then set the
            // title text); the first failure ends the operation, as the
            // throwing DOM step does.
            for mutation in &mutations {
                // Attribution of the binding -> Page mutation route (popup
                // routing, Page.ApplyDOMMutation, lifecycle drains).
                let mut emit_trace = browser_tracing::span("dom", "DOM.ScriptMutation");
                emit_trace.set("mutation_type", mutation.mutation_type as u8 as f64);
                let emitted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    emitter(mutation, runtime)
                }));
                drop(emit_trace);
                match emitted {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) if catches_errors => {
                        outcome = if popup_method {
                            Self::popup_error(&error)
                        } else {
                            Self::type_error(error.message)
                        };
                        break;
                    }
                    Ok(Err(error)) => std::panic::panic_any(error),
                    Err(error) if catches_errors => {
                        if let Some(error) = error.downcast_ref::<std::io::Error>() {
                            outcome = Self::type_error(&error.to_string());
                            break;
                        } else {
                            std::panic::resume_unwind(error);
                        }
                    }
                    Err(error) => std::panic::resume_unwind(error),
                }
            }
            dom::attribute_lifecycle::DrainAttributeLifecycle(&document);
            if let Some(invoke) = reactions {
                if let Some(created) = created {
                    let mut owner = document.borrow_mut();
                    let d = owner.GetDocumentMut();
                    if let Some(index) = d.FindNodeById(created) {
                        d.EnqueueCustomElementUpgradeSubtree(index);
                    }
                }
                invoke(runtime);
                // The upgraded element's wrapper is createElement's answer
                // (its constructor's expandos and prototype live on it).
                if let Some(wrapper) = created.and_then(|id| custom_elements.TakeConstructed(id)) {
                    if outcome.thrown.is_none() && outcome.exception.is_none() {
                        outcome.value = wrapper;
                    }
                }
                let popped = document
                    .borrow_mut()
                    .GetDocumentMut()
                    .PopCustomElementReactionScope();
                assert!(popped, "CEReactions scope must be drained before pop");
            }
            outcome
        }))
    }
}

impl DOMJavaScriptBindings {
    /// Emit a mutation this branch owns. While PrepareInvocation captures
    /// the scoped call's mutations, move it into that slot instead of
    /// lending it to the capturing emitter, which can only clone it.
    pub(super) fn EmitOwnedMutation(&self, mutation: DOMMutation) {
        if Rc::ptr_eq(&self.emit_mutation, &self.capturing_emit_mutation) {
            self.captured_mutation.borrow_mut().push(mutation);
            return;
        }
        (self.emit_mutation.borrow_mut())(&mutation);
    }
}
