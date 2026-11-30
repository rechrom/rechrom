//! The Navigation API interfaces behind their generated `*Impl` traits
//! (idl/navigation.idl, navigation_history_entry.idl,
//! navigation_destination.idl, navigation_transition.idl,
//! navigation_activation.idl, navigation_precommit_controller.idl,
//! navigate_event.idl and their dictionaries).
//!
//! Chromium core/navigation_api/navigation_api.cc, navigate_event.cc,
//! navigation_history_entry.cc, navigation_destination.cc,
//! navigation_transition.cc, navigation_activation.cc. Every algorithm and
//! retained state stays in `interaction`'s owners (NavigationApi,
//! NavigateEventOwner, NavigationController, the entries, destinations,
//! transitions and activation); this module converts IDL values and binds
//! wrappers. The facade dispatches them (`AbortBindings::DispatchGenerated`)
//! in the Window's navigation script invocation
//! (Blink's [CallWith=ScriptState]).
//!
//! Host members (navigate_event.idl header): the NavigateEvent constructor,
//! `formData` and `sourceElement` keep their raw values (a script FormData,
//! a DOM Element of another namespace with its native owner), so they are
//! answered by [`NavigationState::InvokeHost`] over the existing natives.

use super::{Handler, NavigationState};
use crate::idl::{
    self, NavigateEventImpl, NavigationActivationImpl, NavigationDeferPageSwapControllerImpl,
    NavigationDestinationImpl, NavigationHistoryEntryImpl, NavigationImpl,
    NavigationPrecommitControllerImpl, NavigationTransitionImpl,
};
use crate::script_value::{host, value};
use crate::wrapper_store::FetchBindingsHost;
use interaction::default::core::navigation_api::{
    navigate_event::{
        NavigateEventOwner, NavigationController, NavigationFocusReset, NavigationHandler,
        NavigationHistoryBehavior, NavigationInterceptOptions, NavigationNavigateOptions,
        NavigationScrollBehavior,
    },
    navigation_activation::NavigationActivation,
    navigation_api::{
        NavigationApi, NavigationHistoryEntry, NavigationOptions, NavigationReloadOptions,
        NavigationTransition, NavigationType,
    },
    navigation_destination::NavigationDestination,
    navigation_history_entry::NavigationHistoryEntryOwner,
    navigation_transition::NavigationTransitionOwner,
};
use interaction::dispatch::bindings::script_invocation::{
    ScriptInvocation, ScriptNativeObject, Value,
};
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptNull,
};
use std::rc::Rc;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult, ScriptException};

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

fn Type(navigation_type: NavigationType) -> idl::NavigationType {
    match navigation_type {
        NavigationType::Push => idl::NavigationType::Push,
        NavigationType::Replace => idl::NavigationType::Replace,
        NavigationType::Reload => idl::NavigationType::Reload,
        NavigationType::Traverse => idl::NavigationType::Traverse,
    }
}

/// NavigationNavigateOptions (navigation_navigate_options.idl) as
/// NavigationApi::navigate and NavigationPrecommitController::redirect read
/// it. A member whose value is `undefined` is not present (Web IDL
/// dictionary conversion), which the generated reader already applies.
fn NavigateOptions(options: idl::NavigationNavigateOptions) -> NavigationNavigateOptions {
    NavigationNavigateOptions {
        history: match options.history {
            idl::NavigationHistoryBehavior::Auto => NavigationHistoryBehavior::Auto,
            idl::NavigationHistoryBehavior::Push => NavigationHistoryBehavior::Push,
            idl::NavigationHistoryBehavior::Replace => NavigationHistoryBehavior::Replace,
        },
        state: options.state.map(value),
        info: options.info.map(value),
    }
}

/// A NavigationInterceptHandler / NavigationInterceptPrecommitHandler
/// callback (navigation_intercept_options.idl), retained with its task
/// attribution state by the native handler.
fn InterceptHandler(callback: JavaScriptFunction) -> Rc<dyn NavigationHandler> {
    Rc::new(Handler {
        callback: value(HostValue::JavaScriptFunction(callback)),
        task_state: Default::default(),
    })
}

/// The receiver of one generated Navigation API member: wrapper
/// `receiver` of the Window's store (0 for a constructor), the Window's
/// Navigation owners and the current script invocation.
pub struct NavigationBinding<'a> {
    pub state: &'a NavigationState,
    pub store: &'a dyn FetchBindingsHost,
    pub invocation: &'a dyn ScriptInvocation,
    pub receiver: u64,
}

impl NavigationBinding<'_> {
    /// The receiver's native owner as `T` (V8 ToScriptWrappable plus the
    /// generated receiver check).
    fn With<T: 'static, R>(&self, f: impl FnOnce(&T) -> IDLResult<R>) -> IDLResult<R> {
        let object = self.store.ScriptObject(self.receiver).ok_or_else(Illegal)?;
        let typed = object.AsAny().downcast_ref::<T>().ok_or_else(Illegal)?;
        f(typed)
    }
    /// The wrapper of a native owner (ToV8 of a ScriptWrappable), traced
    /// as the projection's `NativeObjectValue` does.
    fn Wrap(&self, object: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
        let id = self.store.EnsureObject(object.clone());
        self.store.Trace(object);
        HostObjectRef { id }
    }
    fn WrapEntry(&self, entry: Option<Rc<dyn NavigationHistoryEntry>>) -> Option<HostObjectRef> {
        entry.map(|entry| self.Wrap(entry))
    }
    /// A thrown script value (TypeError, DOMException, a rejected
    /// precondition) is rethrown as is.
    fn Thrown(&self, error: Value) -> IDLException {
        IDLException::Script(ScriptException {
            thrown: Some(host(&error)),
            exception: None,
        })
    }
    /// NavigationApi's {committed, finished} promise pair
    /// (navigation_result.idl).
    fn Result(
        &self,
        result: Result<
            interaction::default::core::navigation_api::navigation_api_method_tracker::NavigationResult,
            Value,
        >,
    ) -> IDLResult<idl::NavigationResult> {
        let result = result.map_err(|error| self.Thrown(error))?;
        Ok(idl::NavigationResult {
            committed: Some(host(&result.committed.0)),
            finished: Some(host(&result.finished.0)),
        })
    }
}

impl NavigationImpl for NavigationBinding<'_> {
    /// NavigationApi::currentEntry (navigation_api.cc).
    fn currentEntry(&self) -> IDLResult<Option<HostObjectRef>> {
        let entry = self.With(|api: &NavigationApi| Ok(api.CurrentEntry()))?;
        Ok(self.WrapEntry(entry))
    }
    /// NavigationApi::entries: a new sequence per call.
    fn entries(&mut self) -> IDLResult<Vec<HostObjectRef>> {
        let entries = self.With(|api: &NavigationApi| Ok(api.Entries()))?;
        Ok(entries.into_iter().map(|entry| self.Wrap(entry)).collect())
    }
    /// NavigationApi::updateCurrentEntry.
    fn updateCurrentEntry(
        &mut self,
        options: idl::NavigationUpdateCurrentEntryOptions,
    ) -> IDLResult<()> {
        self.With(|api: &NavigationApi| {
            api.UpdateCurrentEntry(self.invocation, value(options.state))
                .map_err(|error| self.Thrown(error))
        })
    }
    fn transition(&self) -> IDLResult<Option<HostObjectRef>> {
        let transition = self.With(|api: &NavigationApi| Ok(api.Transition()))?;
        Ok(transition.map(|transition| self.Wrap(transition)))
    }
    fn activation(&self) -> IDLResult<Option<HostObjectRef>> {
        let activation = self.With(|api: &NavigationApi| Ok(api.Activation()))?;
        Ok(activation.map(|activation| self.Wrap(activation)))
    }
    fn canGoBack(&self) -> IDLResult<bool> {
        self.With(|api: &NavigationApi| Ok(api.CanGoBack()))
    }
    fn canGoForward(&self) -> IDLResult<bool> {
        self.With(|api: &NavigationApi| Ok(api.CanGoForward()))
    }
    fn navigate(
        &mut self,
        url: DOMString,
        options: idl::NavigationNavigateOptions,
    ) -> IDLResult<idl::NavigationResult> {
        let result = self.With(|api: &NavigationApi| {
            Ok(api.Navigate(self.invocation, &url.ToText(), NavigateOptions(options)))
        })?;
        self.Result(result)
    }
    fn reload(&mut self, options: idl::NavigationReloadOptions) -> IDLResult<idl::NavigationResult> {
        let options = NavigationReloadOptions {
            state: options.state.map(value),
            info: options.info.map(value),
        };
        let result = self.With(|api: &NavigationApi| Ok(api.Reload(self.invocation, options)))?;
        self.Result(result)
    }
    fn traverseTo(
        &mut self,
        key: DOMString,
        options: idl::NavigationOptions,
    ) -> IDLResult<idl::NavigationResult> {
        let options = NavigationOptions {
            info: options.info.map(value),
        };
        let result = self.With(|api: &NavigationApi| {
            Ok(api.TraverseTo(self.invocation, &key.ToText(), options))
        })?;
        self.Result(result)
    }
    fn back(&mut self, options: idl::NavigationOptions) -> IDLResult<idl::NavigationResult> {
        let options = NavigationOptions {
            info: options.info.map(value),
        };
        let result = self.With(|api: &NavigationApi| Ok(api.Back(self.invocation, options)))?;
        self.Result(result)
    }
    fn forward(&mut self, options: idl::NavigationOptions) -> IDLResult<idl::NavigationResult> {
        let options = NavigationOptions {
            info: options.info.map(value),
        };
        let result = self.With(|api: &NavigationApi| Ok(api.Forward(self.invocation, options)))?;
        self.Result(result)
    }
}

impl NavigationHistoryEntryImpl for NavigationBinding<'_> {
    fn key(&self) -> IDLResult<DOMString> {
        self.With(|entry: &NavigationHistoryEntryOwner| Ok(DOMString::Text(entry.Key())))
    }
    fn id(&self) -> IDLResult<DOMString> {
        self.With(|entry: &NavigationHistoryEntryOwner| Ok(DOMString::Text(entry.Id())))
    }
    fn url(&self) -> IDLResult<Option<DOMString>> {
        self.With(|entry: &NavigationHistoryEntryOwner| Ok(entry.Url().map(DOMString::Text)))
    }
    fn index(&self) -> IDLResult<i64> {
        self.With(|entry: &NavigationHistoryEntryOwner| Ok(entry.Index() as i64))
    }
    fn sameDocument(&self) -> IDLResult<bool> {
        self.With(|entry: &NavigationHistoryEntryOwner| Ok(entry.SameDocument()))
    }
    /// NavigationHistoryEntry::getState: the deserialized state, or
    /// undefined without one.
    fn getState(&mut self) -> IDLResult<HostValue> {
        self.With(|entry: &NavigationHistoryEntryOwner| match entry.SerializedState() {
            Some(state) => self
                .invocation
                .Deserialize(&state)
                .map(|state| host(&state))
                .map_err(|error| self.Thrown(error)),
            None => Ok(HostValue::default()),
        })
    }
}

impl NavigationDestinationImpl for NavigationBinding<'_> {
    fn key(&self) -> IDLResult<DOMString> {
        self.With(|destination: &NavigationDestination| Ok(DOMString::Text(destination.Key())))
    }
    fn id(&self) -> IDLResult<DOMString> {
        self.With(|destination: &NavigationDestination| Ok(DOMString::Text(destination.Id())))
    }
    fn url(&self) -> IDLResult<DOMString> {
        self.With(|destination: &NavigationDestination| Ok(DOMString::Text(destination.URL())))
    }
    fn index(&self) -> IDLResult<i64> {
        self.With(|destination: &NavigationDestination| Ok(destination.Index() as i64))
    }
    fn sameDocument(&self) -> IDLResult<bool> {
        self.With(|destination: &NavigationDestination| Ok(destination.SameDocument()))
    }
    fn getState(&mut self) -> IDLResult<HostValue> {
        self.With(|destination: &NavigationDestination| {
            destination
                .GetState(self.invocation)
                .map(|state| state.as_ref().map(host).unwrap_or_default())
                .map_err(|error| self.Thrown(error))
        })
    }
}

impl NavigationTransitionImpl for NavigationBinding<'_> {
    fn navigationType(&self) -> IDLResult<idl::NavigationType> {
        self.With(|transition: &NavigationTransitionOwner| Ok(Type(transition.NavigationType())))
    }
    fn from(&self) -> IDLResult<Option<HostObjectRef>> {
        let from = self.With(|transition: &NavigationTransitionOwner| Ok(transition.From()))?;
        Ok(self.WrapEntry(from))
    }
    fn to(&self) -> IDLResult<HostObjectRef> {
        let to = self.With(|transition: &NavigationTransitionOwner| Ok(transition.Destination()))?;
        Ok(self.Wrap(to))
    }
    fn committed(&self) -> IDLResult<HostValue> {
        self.With(|transition: &NavigationTransitionOwner| {
            transition
                .Committed(self.invocation)
                .map(|promise| host(&promise.0))
                .map_err(|error| self.Thrown(error))
        })
    }
    fn finished(&self) -> IDLResult<HostValue> {
        self.With(|transition: &NavigationTransitionOwner| {
            transition
                .Finished(self.invocation)
                .map(|promise| host(&promise.0))
                .map_err(|error| self.Thrown(error))
        })
    }
}

impl NavigationActivationImpl for NavigationBinding<'_> {
    fn entry(&self) -> IDLResult<Option<HostObjectRef>> {
        let entry = self.With(|activation: &NavigationActivation| Ok(activation.Entry()))?;
        Ok(self.WrapEntry(entry))
    }
    fn from(&self) -> IDLResult<Option<HostObjectRef>> {
        let from = self.With(|activation: &NavigationActivation| Ok(activation.From()))?;
        Ok(self.WrapEntry(from))
    }
    fn navigationType(&self) -> IDLResult<idl::NavigationType> {
        self.With(|activation: &NavigationActivation| Ok(Type(activation.NavigationType())))
    }
}

impl NavigateEventImpl for NavigationBinding<'_> {
    fn navigationType(&self) -> IDLResult<idl::NavigationType> {
        self.With(|event: &NavigateEventOwner| Ok(Type(event.NavigationType())))
    }
    fn destination(&self) -> IDLResult<HostObjectRef> {
        let destination = self.With(|event: &NavigateEventOwner| Ok(event.destination.clone()))?;
        Ok(self.Wrap(destination))
    }
    fn canIntercept(&self) -> IDLResult<bool> {
        self.With(|event: &NavigateEventOwner| Ok(event.data.can_intercept))
    }
    fn userInitiated(&self) -> IDLResult<bool> {
        self.With(|event: &NavigateEventOwner| Ok(event.data.user_initiated))
    }
    fn hashChange(&self) -> IDLResult<bool> {
        self.With(|event: &NavigateEventOwner| Ok(event.data.hash_change))
    }
    fn signal(&self) -> IDLResult<HostObjectRef> {
        let signal = self.With(|event: &NavigateEventOwner| Ok(event.Signal()))?;
        Ok(self.Wrap(signal))
    }
    fn downloadRequest(&self) -> IDLResult<Option<DOMString>> {
        self.With(|event: &NavigateEventOwner| {
            Ok(event.data.download_request.clone().map(DOMString::Text))
        })
    }
    fn info(&self) -> IDLResult<HostValue> {
        self.With(|event: &NavigateEventOwner| Ok(host(&event.Info())))
    }
    fn hasUAVisualTransition(&self) -> IDLResult<bool> {
        self.With(|event: &NavigateEventOwner| Ok(event.data.has_ua_visual_transition))
    }
    /// NavigateEvent::intercept (navigate_event.cc).
    fn intercept(&mut self, options: idl::NavigationInterceptOptions) -> IDLResult<()> {
        let options = NavigationInterceptOptions {
            handler: options.handler.map(InterceptHandler),
            precommit_handler: options.precommitHandler.map(InterceptHandler),
            focus_reset: options.focusReset.map(|mode| match mode {
                idl::NavigationFocusReset::AfterTransition => NavigationFocusReset::AfterTransition,
                idl::NavigationFocusReset::Manual => NavigationFocusReset::Manual,
            }),
            scroll: options.scroll.map(|mode| match mode {
                idl::NavigationScrollBehavior::AfterTransition => {
                    NavigationScrollBehavior::AfterTransition
                }
                idl::NavigationScrollBehavior::Manual => NavigationScrollBehavior::Manual,
            }),
        };
        self.With(|event: &NavigateEventOwner| {
            event
                .Intercept(self.invocation, options)
                .map_err(|error| self.Thrown(error))
        })
    }
    /// NavigateEvent::scroll (navigate_event.cc).
    fn scroll(&mut self) -> IDLResult<()> {
        self.With(|event: &NavigateEventOwner| {
            event.Scroll(self.invocation).map_err(|error| self.Thrown(error))
        })
    }
    /// NavigateEvent::deferPageSwap (navigate_event.cc; runtime feature
    /// NavigateEventDeferCrossDocumentCommit, "experimental"). The
    /// options' handler is the NavigationDeferPageSwapHandler the native
    /// event runs with its NavigationDeferPageSwapController. A missing
    /// handler keeps the bootstrap method's TypeError.
    fn deferPageSwap(&mut self, options: idl::NavigationDeferPageSwapOptions) -> IDLResult<()> {
        let handler = options
            .handler
            .ok_or_else(|| IDLException::TypeError("handler is required".into()))?;
        self.With(|event: &NavigateEventOwner| {
            event
                .DeferPageSwap(self.invocation, InterceptHandler(handler))
                .map_err(|error| self.Thrown(error))
        })
    }
}

impl NavigationDeferPageSwapControllerImpl for NavigationBinding<'_> {
    /// NavigationDeferPageSwapController::addRestoreCallback: the callback
    /// runs with the Window's Navigation as its receiver.
    fn addRestoreCallback(&mut self, callback: JavaScriptFunction) -> IDLResult<()> {
        let navigation = self
            .state
            .NavigationOwner()
            .as_ref()
            .map(Rc::downgrade)
            .unwrap_or_default();
        self.With(|controller: &NavigationController| match controller {
            NavigationController::DeferPageSwap(_) => controller
                .AddRestoreCallback(
                    self.invocation,
                    Rc::new(super::Restore {
                        callback: value(HostValue::JavaScriptFunction(callback.clone())),
                        navigation,
                    }),
                )
                .map_err(|error| self.Thrown(error)),
            NavigationController::Precommit(_) => Err(Illegal()),
        })
    }
}

impl NavigationPrecommitControllerImpl for NavigationBinding<'_> {
    /// NavigationPrecommitController::redirect (navigate_event.cc
    /// NavigateEvent::Redirect).
    fn redirect(
        &mut self,
        url: DOMString,
        options: idl::NavigationNavigateOptions,
    ) -> IDLResult<()> {
        self.With(|controller: &NavigationController| match controller {
            NavigationController::Precommit(_) => controller
                .Redirect(self.invocation, &url.ToText(), NavigateOptions(options))
                .map_err(|error| self.Thrown(error)),
            // NavigationDeferPageSwapController has no redirect().
            NavigationController::DeferPageSwap(_) => Err(Illegal()),
        })
    }
    /// NavigationPrecommitController::addHandler.
    fn addHandler(&mut self, handler: JavaScriptFunction) -> IDLResult<()> {
        self.With(|controller: &NavigationController| match controller {
            NavigationController::Precommit(_) => controller
                .AddHandler(self.invocation, InterceptHandler(handler))
                .map_err(|error| self.Thrown(error)),
            NavigationController::DeferPageSwap(_) => Err(Illegal()),
        })
    }
}

impl NavigationState {
    /// The host members of the generated Navigation API interfaces
    /// (navigate_event.idl header), answered by the native reads the
    /// `__navigation*` projection already performs:
    ///
    /// - the NavigateEvent constructor (`__idlConstruct`, receiver 0): its
    ///   wire is `type` then NavigateEventInit in Web IDL member order
    ///   (EventInit's bubbles, cancelable, composed; then canIntercept,
    ///   destination, downloadRequest, formData, hasUAVisualTransition,
    ///   hashChange, info, navigationType, signal, sourceElement,
    ///   userInitiated), `undefined` for a member not present. The
    ///   destination and signal brands were checked by the generated
    ///   wrapper; their values carry the native owner.
    /// - NavigateEvent `formData` (a script FormData) and `sourceElement`
    ///   (an Element of the document's namespace).
    ///
    /// `None` for any other member.
    pub fn InvokeHost(
        &self,
        store: &dyn FetchBindingsHost,
        i: &dyn ScriptInvocation,
        interface: &str,
        receiver: u64,
        member: &str,
        args: &[HostValue],
    ) -> Option<HostResult> {
        if interface != "NavigateEvent" {
            return None;
        }
        let present = |n: usize| args.get(n).cloned().unwrap_or_default();
        // A nullable member's default is null (navigate_event_init.idl).
        let nullable = |n: usize| match args.get(n) {
            None | Some(HostValue::Undefined(_)) => HostValue::Null(JavaScriptNull),
            Some(value) => value.clone(),
        };
        Some(match member {
            "constructor" => {
                // The `__navigationCreateNavigateEvent` argument order:
                // type, navigationType, destination, signal, canIntercept,
                // userInitiated, hashChange, formData, downloadRequest, info,
                // hasUAVisualTransition, sourceElement, bubbles, cancelable,
                // composed.
                let legacy = [
                    present(0),
                    present(11),
                    present(5),
                    present(12),
                    present(4),
                    present(14),
                    present(9),
                    nullable(7),
                    nullable(6),
                    present(10),
                    present(8),
                    nullable(13),
                    present(1),
                    present(2),
                    present(3),
                ];
                self.Invoke(store, i, 0, "__navigationCreateNavigateEvent", &legacy, None)
            }
            "formData" => self.Invoke(store, i, receiver, "__navigationEventFormData", &[], None),
            "sourceElement" => {
                self.Invoke(store, i, receiver, "__navigationEventSourceElement", &[], None)
            }
            _ => return None,
        })
    }
}
