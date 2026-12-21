//! The promise plumbing the WritableStream, TransformStream and pipe
//! algorithms use: Blink's ScriptPromiseResolver<IDLUndefined>
//! (bindings/core/v8/script_promise_resolver.h) as a settled-aware
//! capability, and ScriptPromise::Then with ThenCallable reactions
//! (bindings/core/v8/script_promise.h) as closures over their Members.
//!
//! Each reaction lists the native objects it keeps (its Members): the
//! realm's callback function captures their wrappers, so the objects stay
//! reachable while the reaction is pending, as Blink's traced ThenCallable
//! keeps them.

use interaction::script::{
    PromiseReaction, ScriptInvocation, ScriptNativeObject, ScriptPromise, ScriptPromiseCapability,
    Value,
};
use std::cell::Cell;
use std::rc::Rc;

/// ScriptPromiseResolver<IDLUndefined>: a promise and its resolving
/// functions; settling twice is a no-op, as in Blink.
pub struct StreamPromiseResolver {
    capability: ScriptPromiseCapability,
    settled: Cell<bool>,
}

impl StreamPromiseResolver {
    /// MakeGarbageCollected<ScriptPromiseResolver<IDLUndefined>>. `None`
    /// only when the realm cannot create a promise.
    pub fn Create(i: &dyn ScriptInvocation) -> Option<Rc<Self>> {
        let capability = i.NewPromiseCapability().ok()?;
        Some(Rc::new(Self {
            capability,
            settled: Cell::new(false),
        }))
    }

    /// ScriptPromiseResolver::Promise.
    pub fn Promise(&self) -> ScriptPromise {
        self.capability.promise.clone()
    }

    /// Whether the promise is no longer pending (v8::Promise::State() !=
    /// kPending).
    pub fn IsSettled(&self) -> bool {
        self.settled.get()
    }

    /// ScriptPromiseResolver::Resolve() (with undefined).
    pub fn Resolve(&self, i: &dyn ScriptInvocation) {
        self.ResolveWith(i, i.Undefined());
    }

    /// ScriptPromiseResolver::Resolve(value): a promise value is adopted.
    pub fn ResolveWith(&self, i: &dyn ScriptInvocation, value: Value) {
        if self.settled.replace(true) {
            return;
        }
        let _ = i.Call(&self.capability.resolve, &i.Undefined(), &[value]);
    }

    /// ScriptPromiseResolver::Reject(error).
    pub fn Reject(&self, i: &dyn ScriptInvocation, error: Value) {
        if self.settled.replace(true) {
            return;
        }
        let _ = i.Call(&self.capability.reject, &i.Undefined(), &[error]);
    }

    /// Reject, then Promise().MarkAsHandled() (Blink's MarkAsSilent /
    /// Reject / MarkAsHandled sequence).
    pub fn RejectHandled(&self, i: &dyn ScriptInvocation, error: Value) {
        self.Reject(i, error);
        i.MarkPromiseHandled(&self.capability.promise);
    }

    /// The resolver's script values (its Trace).
    pub fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.capability.promise.0.clone());
        visit(self.capability.resolve.clone());
        visit(self.capability.reject.clone());
    }
}

/// A ThenCallable over a closure; `captures` are its Members.
struct ClosureReaction {
    run: Box<dyn Fn(&dyn ScriptInvocation, Value)>,
    captures: Vec<Rc<dyn ScriptNativeObject>>,
}

impl PromiseReaction for ClosureReaction {
    fn React(&self, i: &dyn ScriptInvocation, value: Value) {
        (self.run)(i, value)
    }
    fn Captures(&self) -> Vec<Rc<dyn ScriptNativeObject>> {
        self.captures.clone()
    }
}

/// ScriptPromise::Then(onFulfilled, onRejected) whose derived promise is
/// not used.
pub fn Then(
    i: &dyn ScriptInvocation,
    promise: &ScriptPromise,
    captures: Vec<Rc<dyn ScriptNativeObject>>,
    fulfilled: impl Fn(&dyn ScriptInvocation, Value) + 'static,
    rejected: impl Fn(&dyn ScriptInvocation, Value) + 'static,
) {
    let _ = i.PerformPromiseThen(
        promise,
        Rc::new(ClosureReaction {
            run: Box::new(fulfilled),
            captures: captures.clone(),
        }),
        Rc::new(ClosureReaction {
            run: Box::new(rejected),
            captures,
        }),
    );
}

/// The outcome of a reaction whose derived promise is used: a value (a
/// promise is adopted) or a thrown exception.
pub type ReactionResult = Result<Value, Value>;

/// ScriptPromise::Then(onFulfilled, onRejected) returning the derived
/// promise: each step's result resolves it, its exception rejects it.
/// `None` only when the realm cannot create a promise.
pub fn ThenDerived(
    i: &dyn ScriptInvocation,
    promise: &ScriptPromise,
    captures: Vec<Rc<dyn ScriptNativeObject>>,
    fulfilled: impl Fn(&dyn ScriptInvocation, Value) -> ReactionResult + 'static,
    rejected: impl Fn(&dyn ScriptInvocation, Value) -> ReactionResult + 'static,
) -> Option<ScriptPromise> {
    let derived = StreamPromiseResolver::Create(i)?;
    let on_fulfilled = derived.clone();
    let on_rejected = derived.clone();
    Then(
        i,
        promise,
        captures,
        move |i, value| match fulfilled(i, value) {
            Ok(value) => on_fulfilled.ResolveWith(i, value),
            Err(error) => on_fulfilled.Reject(i, error),
        },
        move |i, reason| match rejected(i, reason) {
            Ok(value) => on_rejected.ResolveWith(i, value),
            Err(error) => on_rejected.Reject(i, error),
        },
    );
    Some(derived.Promise())
}

/// A reaction step that passes the fulfillment value on.
pub fn PassValue(_: &dyn ScriptInvocation, value: Value) -> ReactionResult {
    Ok(value)
}

/// A reaction step that rethrows the rejection reason.
pub fn PassReason(_: &dyn ScriptInvocation, reason: Value) -> ReactionResult {
    Err(reason)
}

/// PromiseAll<IDLUndefined>::GetPromiseForWaitingForAll
/// (bindings/core/v8/script_promise.h, "getting a promise to wait for all"):
/// fulfilled with undefined once every promise fulfilled, rejected with the
/// first rejection. `None` only when the realm cannot create a promise.
pub fn WaitForAll(i: &dyn ScriptInvocation, promises: Vec<ScriptPromise>) -> Option<ScriptPromise> {
    let resolver = StreamPromiseResolver::Create(i)?;
    if promises.is_empty() {
        resolver.Resolve(i);
        return Some(resolver.Promise());
    }
    let remaining = Rc::new(Cell::new(promises.len()));
    for promise in &promises {
        let on_fulfilled = resolver.clone();
        let on_rejected = resolver.clone();
        let remaining = remaining.clone();
        Then(
            i,
            promise,
            Vec::new(),
            move |i, _| {
                remaining.set(remaining.get() - 1);
                if remaining.get() == 0 {
                    on_fulfilled.Resolve(i);
                }
            },
            move |i, reason| on_rejected.Reject(i, reason),
        );
    }
    Some(resolver.Promise())
}
