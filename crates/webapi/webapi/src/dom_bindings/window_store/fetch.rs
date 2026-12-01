//! fetch() on the Window (GlobalFetch::ScopedFetcher::Fetch,
//! core/fetch/global_fetch.cc:65-170, and FetchManager::Loader,
//! fetch_manager.cc): the generated Window's `fetch` host member. The
//! Request is the result of invoking the initial value of Request as
//! constructor (`__fetchRequest`, captured by the DOM bootstrap); the
//! fetch area prepares the load (`webapi_fetch::global_fetch`), the
//! Window's loader runs it and its networking task settles the promise
//! with a native Response. An abort of the request's signal cancels the
//! load and rejects with the signal's reason (FetchManager::Loader::Abort),
//! once the abort steps that ran the algorithm return.
use super::*;
use interaction::default::core::dom::abort_signal::AbortAlgorithm;
use webapi_fetch::global_fetch::{self, FetchStart};
use webapi_fetch::request::Request;
use webapi_fetch::xml_http_request::NativeResult;

/// A fetch() in flight: its promise's resolving functions and the abort
/// algorithm registered on its request's signal.
pub(super) struct PendingFetch {
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    _abort: Option<Rc<interaction::default::core::dom::abort_signal::AlgorithmHandle>>,
}

/// The abort algorithm of a fetch() in flight (fetch_manager.cc's
/// Loader::Abort): the reason is recorded for the aborting invocation,
/// which cancels the load and rejects the promise when it returns.
struct FetchAbortAlgorithm {
    owner: Weak<WindowWrapperStore>,
    id: u64,
    signal: Weak<AbortSignal>,
}

impl AbortAlgorithm for FetchAbortAlgorithm {
    fn Run(&self, invocation: &dyn AbortSignalInvocation) {
        let (Some(owner), Some(signal)) = (self.owner.upgrade(), self.signal.upgrade()) else {
            return;
        };
        let reason = host(&signal.Reason(invocation));
        owner.fetch_aborts.borrow_mut().push((self.id, reason));
    }
}

impl WindowWrapperStore {
    /// The DOM bootstrap's capture of the initial Request constructor.
    pub(in crate::dom_bindings) fn BindFetchRequestConstructor(&self, callback: &JavaScriptFunction) {
        *self.fetch_request.borrow_mut() = Some(callback.clone());
    }

    fn Settle(
        runtime: &mut dyn JavaScriptHostRuntime,
        function: &JavaScriptFunction,
        value: HostValue,
    ) {
        let result = runtime.CallValue(
            &HostValue::JavaScriptFunction(function.clone()),
            &HostValue::default(),
            &[value],
        );
        if let Some(thrown) = result.thrown {
            runtime.ReportException(&thrown);
        }
    }

    /// The thrown value of a failed call (an exception record becomes a
    /// new error of its kind).
    fn ThrownValue(runtime: &mut dyn JavaScriptHostRuntime, result: HostResult) -> HostValue {
        match (result.thrown, result.exception) {
            (Some(thrown), _) => thrown,
            (None, Some(exception)) => runtime.NewError(exception.kind, &exception.message),
            (None, None) => HostValue::default(),
        }
    }

    /// The Response wrapper of `response`.
    fn ResponseValue(&self, response: Rc<webapi_fetch::response::Response>) -> HostValue {
        let id = self.EnsureObject(response.clone());
        self.Trace(response);
        self.NativeValue(id)
    }

    /// GlobalFetch::fetch(input, init): the promise of a Response. "Let |r|
    /// be the associated request of the result of invoking the initial
    /// value of Request as constructor with |input| and |init| as
    /// arguments. If this throws an exception, reject |p| with it." The
    /// bootstrap's `__fetchRequest` constructs the Request and hands its
    /// wrapper back to [`Self::FetchStart`] (`__fetchStart`), which returns
    /// the promise.
    pub(in crate::dom_bindings) fn Fetch(
        &self,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let constructor = self.fetch_request.borrow().clone();
        let (Some(constructor), false) = (constructor, self.destroyed.get()) else {
            return match webapi_fetch::promise::Rejected(
                runtime,
                JavaScriptExceptionKind::kTypeError,
                "The global scope is shutting down.",
            ) {
                Ok(value) => HostResult { value, ..Default::default() },
                Err(_) => HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    "The global scope is shutting down.",
                ),
            };
        };
        let input = args.first().cloned().unwrap_or_default();
        let init = args.get(1).cloned().unwrap_or_default();
        let created = runtime.CallValue(
            &HostValue::JavaScriptFunction(constructor),
            &HostValue::default(),
            &[input, init],
        );
        if created.thrown.is_none() && created.exception.is_none() {
            return created;
        }
        let reason = Self::ThrownValue(runtime, created);
        match webapi_fetch::promise::RejectedWith(runtime, reason) {
            Ok(value) => HostResult { value, ..Default::default() },
            Err(_) => HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "fetch() could not create its promise",
            ),
        }
    }

    /// ScopedFetcher::Fetch after Request::Create: start the load of the
    /// Request wrapper `args[0]` and return its promise.
    pub(super) fn FetchStart(
        &self,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let capability = match runtime.NewPromiseCapability() {
            Ok(capability) => capability,
            Err(exception) => {
                return HostResult {
                    exception: Some(exception),
                    ..Default::default()
                }
            }
        };
        let promise = HostResult {
            value: capability.promise.clone(),
            ..Default::default()
        };
        let type_error = |runtime: &mut dyn JavaScriptHostRuntime, message: &str| {
            let error = runtime.NewError(JavaScriptExceptionKind::kTypeError, message);
            Self::Settle(runtime, &capability.reject, error);
        };
        if self.destroyed.get() {
            type_error(runtime, "The global scope is shutting down.");
            return promise;
        }
        let request = args.first().and_then(|value| self.NativeFromValue::<Request>(value));
        let Some(request) = request else {
            type_error(runtime, "Failed to fetch");
            return promise;
        };
        // FetchManager::Fetch: an aborted signal rejects with its reason.
        if let Err(reason) = request.signal.ThrowIfAborted() {
            Self::Settle(runtime, &capability.reject, host(&reason));
            return promise;
        }
        let referrer = self
            .document
            .borrow()
            .upgrade()
            .map(|document| document.borrow().GetDocument().DocumentURL().to_owned())
            .unwrap_or_default();
        match global_fetch::StartFetch(self, &request, &referrer) {
            Err(_) => type_error(runtime, "Failed to fetch"),
            Ok(FetchStart::Response(response)) => {
                let value = self.ResponseValue(response);
                Self::Settle(runtime, &capability.resolve, value);
            }
            Ok(FetchStart::Network(data)) => {
                let Some(loader) = self.xhr_loader.get().cloned() else {
                    type_error(runtime, "Failed to fetch");
                    return promise;
                };
                let id = loader.borrow_mut().StartFetch(&data);
                let abort = request.signal.AddScopedAlgorithm(Rc::new(FetchAbortAlgorithm {
                    owner: self.self_.clone(),
                    id,
                    signal: Rc::downgrade(&request.signal),
                }));
                self.fetches.borrow_mut().insert(
                    id,
                    PendingFetch {
                        resolve: capability.resolve.clone(),
                        reject: capability.reject.clone(),
                        _abort: abort,
                    },
                );
            }
        }
        promise
    }

    /// The Window's networking task delivers fetch() load `id`: resolve
    /// with the network Response, or reject with "Failed to fetch".
    pub(super) fn CompleteFetch(
        &self,
        id: u64,
        result: NativeResult,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        let Some(pending) = self.fetches.borrow_mut().remove(&id) else {
            return;
        };
        match result {
            NativeResult::Finished(response) => {
                let value = self.ResponseValue(global_fetch::NetworkResponse(response));
                Self::Settle(runtime, &pending.resolve, value);
            }
            NativeResult::Failed(_) | NativeResult::TimedOut => {
                let error = runtime.NewError(JavaScriptExceptionKind::kTypeError, "Failed to fetch");
                Self::Settle(runtime, &pending.reject, error);
            }
        }
    }

    /// Loader::Abort for every fetch() whose signal aborted during the
    /// invocation that ends: cancel the load and reject with the reason.
    pub(super) fn RunFetchAborts(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        let aborted = std::mem::take(&mut *self.fetch_aborts.borrow_mut());
        for (id, reason) in aborted {
            let Some(pending) = self.fetches.borrow_mut().remove(&id) else {
                continue;
            };
            if let Some(loader) = self.xhr_loader.get() {
                loader.borrow_mut().CancelNative(id);
            }
            Self::Settle(runtime, &pending.reject, reason);
        }
    }

    /// ExecutionContext teardown: fetches in flight are dropped.
    pub(super) fn FetchContextDestroyed(&self) {
        let ids: Vec<u64> = self.fetches.borrow_mut().drain().map(|(id, _)| id).collect();
        if let Some(loader) = self.xhr_loader.get() {
            for id in ids {
                loader.borrow_mut().CancelNative(id);
            }
        }
        self.fetch_aborts.borrow_mut().clear();
    }
}
