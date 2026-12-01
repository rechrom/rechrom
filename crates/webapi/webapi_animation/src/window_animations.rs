//! The Window's Web Animations objects over the Window's wrapper store and
//! the Document's AnimationEngine.
//!
//! An Animation (core/animation/animation.h), a KeyframeEffect
//! (keyframe_effect.h) and a DocumentTimeline (document_timeline.h) are
//! native objects of the Window store bound to their engine object by id:
//! the timing model (start / hold time, pending tasks, the finished-state
//! procedure, keyframes, timing, sampling into the Animation cascade
//! bucket) is `animation::script_animation`, which the area reaches
//! through the Page's [`AnimationHost`] door. This area owns what script
//! sees of it: the wrappers, the ready / finished promises
//! (AnimationPromise), the AnimationPlaybackEvents queued as animation-frame
//! events (Document::EnqueueAnimationFrameEvent, dispatched before the next
//! frame's requestAnimationFrame callbacks), the async-finish microtask and
//! the [ActiveScriptWrappable] root of an animation that is not idle.
//!
//! The facade implements [`AnimationStore`] for its Window store (the
//! events area's AnimationPlaybackEvent and the CSS area's computed values
//! are cross-area hand-offs) and routes the generated members here
//! ([`PrepareAnimationMember`]); Element.animate / getAnimations and
//! Document.timeline / getAnimations (the DOM area's animatable.idl /
//! document_animation.idl) reach [`Animate`], [`GetAnimations`] and
//! [`DocumentTimelineWrapper`] through the facade.

use crate::doors::AnimationHost;
use crate::effect_input::ParseKeyframesArgument;
use crate::idl;
use crate::timing_input::{self, TimingInput};
use animation::script_animation::{
    self, AnimationEventKind, AnimationPromiseKind, AnimationPromiseState, ScriptAnimationError,
    ScriptAnimationNotification, ScriptAnimations, ScriptComposite, ScriptKeyframe,
    DOCUMENT_TIMELINE,
};
use cssom::CSSDeclaration;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use interaction::dispatch::core::dom::events::event::{EventClock, EventRef, EventTargetRef};
use interaction::dispatch::core::dom::events::event_target::{
    EventTarget, ScopedEventListenerInvoker,
};
use javascript::javascript_runtime::{
    HostCall, HostContinuation, HostObjectRef, HostObjectTraceChange as C, HostResult, HostValue,
    JavaScriptExceptionKind, JavaScriptFunction, JavaScriptHostRuntime, JavaScriptNativeFunction,
};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::{Rc, Weak};
use webapi_bindings::idl::{IDLException, IDLOperation, IDLResult, ScriptException};
use webapi_bindings::wrapper_store::{GeneratedCall, NativeObjectStore};

/// [ActiveScriptWrappable] root reason of an Animation with pending
/// activity (Animation::HasPendingActivity, animation.cc:2313-2350), as
/// XMLHttpRequest's.
const PENDING_ACTIVITY_ROOT: u64 = 13;

/// The interfaces of this area.
pub const ANIMATION_INTERFACES: &[&str] = &[
    "Animation",
    "AnimationEffect",
    "KeyframeEffect",
    "AnimationTimeline",
    "DocumentTimeline",
];

// ------------------------------------------------------------ natives

/// One materialized AnimationPromise of a generation of the engine's
/// promise property, and its resolving functions while pending.
#[derive(Clone)]
struct PromiseRecord {
    generation: u64,
    promise: HostValue,
    settle: Option<(JavaScriptFunction, JavaScriptFunction)>,
}

/// Animation (animation.h): the script object of an engine animation.
pub struct Animation {
    engine_id: u64,
    target: Rc<EventTarget>,
    id: RefCell<String>,
    ready: RefCell<Option<PromiseRecord>>,
    finished: RefCell<Option<PromiseRecord>>,
    persisted: Cell<bool>,
}

impl Animation {
    pub fn EngineId(&self) -> u64 {
        self.engine_id
    }
    fn Promise(&self, kind: AnimationPromiseKind) -> &RefCell<Option<PromiseRecord>> {
        match kind {
            AnimationPromiseKind::Ready => &self.ready,
            AnimationPromiseKind::Finished => &self.finished,
        }
    }
}

impl ScriptNativeObject for Animation {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Animation"
    }
    fn EventTarget(&self) -> Option<Rc<EventTarget>> {
        Some(self.target.clone())
    }
}

/// KeyframeEffect (keyframe_effect.h): the script object of an engine
/// effect.
pub struct KeyframeEffect {
    engine_id: u64,
    pseudo_element: RefCell<Option<String>>,
}

impl ScriptNativeObject for KeyframeEffect {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "KeyframeEffect"
    }
}

/// DocumentTimeline (document_timeline.h): the script object of an engine
/// timeline (the Document's default one is `document.timeline`).
pub struct DocumentTimeline {
    engine_id: u64,
}

impl ScriptNativeObject for DocumentTimeline {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "DocumentTimeline"
    }
}

/// The Window's animation objects by engine id, the Document's queued
/// animation-frame events and the rooted Animation wrappers.
#[derive(Default)]
pub struct WindowAnimationState {
    host: RefCell<Option<Rc<dyn AnimationHost>>>,
    animations: RefCell<BTreeMap<u64, Rc<Animation>>>,
    effects: RefCell<HashMap<u64, Rc<KeyframeEffect>>>,
    timelines: RefCell<HashMap<u64, Rc<DocumentTimeline>>>,
    events: RefCell<Vec<(Rc<Animation>, EventRef)>>,
    rooted: RefCell<HashSet<u64>>,
}

impl WindowAnimationState {
    /// The current Document's AnimationEngine door (a Document replaced in
    /// the same Window binds its own).
    pub fn BindHost(&self, host: Option<Rc<dyn AnimationHost>>) {
        let mut slot = self.host.borrow_mut();
        let same = match (&*slot, &host) {
            (Some(current), Some(new)) => Rc::ptr_eq(current, new),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        *slot = host;
        // The previous Document's engine objects are gone.
        self.animations.borrow_mut().clear();
        self.effects.borrow_mut().clear();
        self.timelines.borrow_mut().clear();
        self.events.borrow_mut().clear();
    }
    pub fn Host(&self) -> Option<Rc<dyn AnimationHost>> {
        self.host.borrow().clone()
    }
    /// Whether animation-frame events wait for the next frame.
    pub fn HasPendingEvents(&self) -> bool {
        !self.events.borrow().is_empty()
    }
}

/// The Window's wrapper store as the animation members borrow it.
pub trait AnimationStore: NativeObjectStore<Native = dyn ScriptNativeObject> {
    /// The animation state of this Window.
    fn AnimationState(&self) -> &WindowAnimationState;
    /// This store, weakly (microtasks and tasks outlive the call).
    fn WeakAnimationStore(&self) -> Weak<Self>
    where
        Self: Sized;
    /// A generic EventTarget of this realm for the native object bound at
    /// `id` (EventTarget::Create's target).
    fn CreateEventTarget(&self, id: u64) -> Rc<EventTarget>;
    /// The embedding's event clock, once bound.
    fn EventClock(&self) -> Option<Rc<dyn EventClock>>;
    /// Run `callback` with the Window's listener invoker over `runtime`.
    fn WithAnimationEventInvocation(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        callback: &mut dyn FnMut(&dyn ScopedEventListenerInvoker),
    );
    /// The events area's trusted AnimationPlaybackEvent.
    fn CreateAnimationPlaybackEvent(
        &self,
        clock: &dyn EventClock,
        event_type: &str,
        current_time: Option<f64>,
        timeline_time: Option<f64>,
    ) -> EventRef;
    /// The CSS area's computed values of `properties` (CSS names) of
    /// element `node`: the underlying values of neutral keyframes.
    fn UnderlyingValues(&self, node: u64, properties: &[String]) -> Vec<CSSDeclaration>;
    /// Whether wrapper `id` is an Element of the current Document.
    fn IsElement(&self, id: u64) -> bool;
    /// Post `task` on the Window's DOM manipulation task source.
    fn PostAnimationTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>);
}

fn IllegalInvocation() -> HostResult {
    HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation")
}

fn Native<T: Any, S: AnimationStore>(store: &S, id: u64) -> Option<Rc<T>> {
    let object: Rc<dyn Any> = store.ScriptObject(id)?;
    object.downcast().ok()
}

fn MapError(error: ScriptAnimationError) -> IDLException {
    match error {
        ScriptAnimationError::InvalidState(message) => IDLException::DOM("InvalidStateError", message),
        ScriptAnimationError::TypeError(message) => IDLException::TypeError(message.into()),
        ScriptAnimationError::UnknownObject => IDLException::TypeError("Illegal invocation".into()),
    }
}

/// Run `operation` on the Document's script animations.
fn Engine<S: AnimationStore, R>(
    store: &S,
    operation: impl FnOnce(&mut ScriptAnimations) -> R,
) -> IDLResult<R> {
    let host = store.AnimationState().Host().ok_or_else(|| {
        IDLException::DOM("InvalidStateError", "The document has no animation timeline.")
    })?;
    let mut operation = Some(operation);
    let mut result = None;
    host.Run(&mut |script| {
        if let Some(operation) = operation.take() {
            result = Some(operation(script));
        }
    });
    result.ok_or_else(|| IDLException::DOM("InvalidStateError", "The document has no animation timeline."))
}

/// The native Animation of engine animation `engine_id`, created (with a
/// new wrapper and EventTarget) on first use.
fn AnimationNative<S: AnimationStore>(store: &S, engine_id: u64) -> Rc<Animation> {
    if let Some(native) = store.AnimationState().animations.borrow().get(&engine_id) {
        return native.clone();
    }
    let id = store.Allocate();
    let native = Rc::new(Animation {
        engine_id,
        target: store.CreateEventTarget(id),
        id: RefCell::new(String::new()),
        ready: RefCell::new(None),
        finished: RefCell::new(None),
        persisted: Cell::new(false),
    });
    store.StoreAt(id, native.clone());
    store
        .AnimationState()
        .animations
        .borrow_mut()
        .insert(engine_id, native.clone());
    native
}

fn EffectNative<S: AnimationStore>(store: &S, engine_id: u64) -> Rc<KeyframeEffect> {
    store
        .AnimationState()
        .effects
        .borrow_mut()
        .entry(engine_id)
        .or_insert_with(|| {
            Rc::new(KeyframeEffect {
                engine_id,
                pseudo_element: RefCell::new(None),
            })
        })
        .clone()
}

fn TimelineNative<S: AnimationStore>(store: &S, engine_id: u64) -> Rc<DocumentTimeline> {
    store
        .AnimationState()
        .timelines
        .borrow_mut()
        .entry(engine_id)
        .or_insert_with(|| Rc::new(DocumentTimeline { engine_id }))
        .clone()
}

fn Wrapper<S: AnimationStore>(store: &S, native: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
    HostObjectRef {
        id: store.EnsureObject(native),
    }
}

fn Rethrown(result: HostResult) -> IDLResult<HostValue> {
    if result.thrown.is_some() || result.exception.is_some() {
        return Err(IDLException::Script(ScriptException {
            thrown: result.thrown,
            exception: result.exception,
        }));
    }
    Ok(result.value)
}

// ------------------------------------------------------------ promises,
// events, roots

/// Resolve (with the Animation) or reject (with an AbortError) the
/// materialized promise of `generation`.
fn SettlePromise<S: AnimationStore>(
    store: &S,
    runtime: &mut dyn JavaScriptHostRuntime,
    animation: &Rc<Animation>,
    kind: AnimationPromiseKind,
    generation: u64,
    resolved: bool,
) {
    let settle = {
        let mut slot = animation.Promise(kind).borrow_mut();
        match slot.as_mut() {
            Some(record) if record.generation == generation => record.settle.take(),
            _ => None,
        }
    };
    let Some((resolve, reject)) = settle else {
        return;
    };
    let value = if resolved {
        HostValue::Object(Wrapper(store, animation.clone()))
    } else {
        store.Exception("AbortError", "The user aborted a request.")
    };
    let function = if resolved { resolve } else { reject };
    let _ = runtime.CallValue(&HostValue::JavaScriptFunction(function), &HostValue::default(), &[value]);
}

/// The microtask of Animation::ScheduleAsyncFinish.
struct AsyncFinishMicrotask<S: AnimationStore> {
    store: Weak<S>,
    animation: u64,
}

impl<S: AnimationStore> JavaScriptNativeFunction for AsyncFinishMicrotask<S> {
    fn Call(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        _receiver: &HostValue,
        _arguments: &[HostValue],
    ) -> HostResult {
        if let Some(store) = self.store.upgrade() {
            let animation = self.animation;
            if Engine(&*store, |script| script.AsyncFinishMicrotask(animation)).is_ok() {
                ProcessNotifications(&store, runtime);
            }
        }
        HostResult::default()
    }
}

/// Apply the engine's queued notifications: settle promises, enqueue the
/// async-finish microtasks and queue the AnimationPlaybackEvents of
/// animations with listeners of their type
/// (Document::EnqueueAnimationFrameEvent). Then update the roots.
pub fn ProcessNotifications<S: AnimationStore>(store: &Rc<S>, runtime: &mut dyn JavaScriptHostRuntime) {
    let Ok(notifications) = Engine(&**store, |script| script.TakeNotifications()) else {
        return;
    };
    for notification in notifications {
        match notification {
            ScriptAnimationNotification::SettlePromise {
                animation,
                promise,
                generation,
                resolved,
            } => {
                let native = store.AnimationState().animations.borrow().get(&animation).cloned();
                if let Some(native) = native {
                    SettlePromise(&**store, runtime, &native, promise, generation, resolved);
                }
            }
            ScriptAnimationNotification::ScheduleAsyncFinish { animation } => {
                let task: Rc<dyn JavaScriptNativeFunction> = Rc::new(AsyncFinishMicrotask {
                    store: store.WeakAnimationStore(),
                    animation,
                });
                if let HostValue::JavaScriptFunction(function) =
                    runtime.CreateNativeFunction(task).value
                {
                    let _ = runtime.EnqueueMicrotask(&function);
                }
            }
            ScriptAnimationNotification::QueueEvent {
                animation,
                kind,
                current_time,
                timeline_time,
            } => {
                let native = store.AnimationState().animations.borrow().get(&animation).cloned();
                let Some(native) = native else { continue };
                let event_type = match kind {
                    AnimationEventKind::Finish => "finish",
                    AnimationEventKind::Cancel => "cancel",
                };
                // Animation::QueueFinishedEvent / cancel: only with
                // listeners of the type.
                if !native.target.HasEventListenersForType(event_type) {
                    continue;
                }
                let Some(clock) = store.EventClock() else { continue };
                let event = store.CreateAnimationPlaybackEvent(
                    clock.as_ref(),
                    event_type,
                    current_time,
                    timeline_time,
                );
                store.AnimationState().events.borrow_mut().push((native, event));
            }
        }
    }
    SyncRoots(&**store);
}

/// Root the wrapper of every Animation with pending activity
/// (Animation::HasPendingActivity: not idle, or a queued event); release
/// the others.
fn SyncRoots<S: AnimationStore>(store: &S) {
    let animations = store
        .AnimationState()
        .animations
        .borrow()
        .values()
        .cloned()
        .collect::<Vec<_>>();
    let queued = store
        .AnimationState()
        .events
        .borrow()
        .iter()
        .map(|(animation, _)| animation.engine_id)
        .collect::<HashSet<_>>();
    let states = Engine(store, |script| {
        animations
            .iter()
            .map(|animation| {
                script.PlayState(animation.engine_id) != script_animation::ScriptPlayState::Idle
                    || script.Pending(animation.engine_id)
            })
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let mut changes = Vec::new();
    let mut rooted = store.AnimationState().rooted.borrow_mut();
    for (animation, active) in animations.iter().zip(states) {
        let Some(id) = store.WrapperId(animation.ScriptIdentity()) else {
            continue;
        };
        let want = active || queued.contains(&animation.engine_id);
        if want && rooted.insert(id) {
            changes.push(C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: true,
            });
        } else if !want && rooted.remove(&id) {
            changes.push(C::Root {
                id,
                reason: PENDING_ACTIVITY_ROOT,
                rooted: false,
            });
        }
    }
    drop(rooted);
    if !changes.is_empty() {
        store.Publish(changes);
    }
}

/// ScriptedAnimationController::DispatchEvents for the Document's queued
/// AnimationPlaybackEvents, before the frame's requestAnimationFrame
/// callbacks; first the frame's timing update notifications
/// (DocumentAnimations::UpdateAnimationTimingForAnimationFrame) and its
/// microtask checkpoint.
pub fn DispatchAnimationFrameEvents<S: AnimationStore>(store: &Rc<S>, runtime: &mut dyn JavaScriptHostRuntime) {
    ProcessNotifications(store, runtime);
    for error in runtime.PerformMicrotaskCheckpoint() {
        let _ = error;
    }
    let events = std::mem::take(&mut *store.AnimationState().events.borrow_mut());
    if events.is_empty() || store.IsContextDestroyed() {
        return;
    }
    store.WithAnimationEventInvocation(runtime, &mut |invoker| {
        for (animation, event) in &events {
            let target = animation.target.clone();
            if target.GetExecutionContext().is_none() {
                continue;
            }
            let current: EventTargetRef = target.clone();
            target.DispatchEventInternalWithTarget(event, current, Some(invoker));
        }
    });
    SyncRoots(&**store);
}

/// The notifications of PendingAnimations::Update after paint: script is
/// forbidden during the lifecycle, so the promises settle in a posted task
/// (Animation::ResolvePromiseMaybeAsync).
pub fn PostPendingNotifications<S: AnimationStore>(store: &Rc<S>) {
    let weak = store.WeakAnimationStore();
    store.PostAnimationTask(Box::new(move |runtime| {
        if let Some(store) = weak.upgrade() {
            ProcessNotifications(&store, runtime);
        }
    }));
}

// ------------------------------------------------------------ bindings

/// The receiver of one generated member: wrapper `receiver` of the
/// Window's store (0 for a constructor), with the realm runtime (promises,
/// keyframe conversion).
pub struct AnimationBinding<'a, S: AnimationStore> {
    pub store: &'a Rc<S>,
    pub runtime: RefCell<&'a mut dyn JavaScriptHostRuntime>,
    pub receiver: u64,
}

impl<S: AnimationStore> AnimationBinding<'_, S> {
    fn AnimationReceiver(&self) -> IDLResult<Rc<Animation>> {
        Native::<Animation, S>(self.store, self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn EffectReceiver(&self) -> IDLResult<Rc<KeyframeEffect>> {
        Native::<KeyframeEffect, S>(self.store, self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn TimelineReceiver(&self) -> IDLResult<Rc<DocumentTimeline>> {
        Native::<DocumentTimeline, S>(self.store, self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Engine<R>(&self, operation: impl FnOnce(&mut ScriptAnimations) -> R) -> IDLResult<R> {
        Engine(&**self.store, operation)
    }
    fn Mutate(
        &self,
        operation: impl FnOnce(&mut ScriptAnimations) -> Result<(), ScriptAnimationError>,
    ) -> IDLResult<()> {
        let result = self.Engine(operation)?;
        ProcessNotifications(self.store, &mut **self.runtime.borrow_mut());
        result.map_err(MapError)
    }

    /// Animation::ready / Animation::finished: the promise of the
    /// property's current generation, created on first read and marked
    /// handled (no unhandled-rejection report).
    fn PromiseOf(&self, kind: AnimationPromiseKind) -> IDLResult<HostValue> {
        let animation = self.AnimationReceiver()?;
        let engine_id = animation.engine_id;
        let (generation, state) = self
            .Engine(|script| script.ReadPromise(engine_id, kind))?
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        if let Some(record) = animation.Promise(kind).borrow().as_ref() {
            if record.generation == generation {
                return Ok(record.promise.clone());
            }
        }
        let wrapper = HostValue::Object(Wrapper(&**self.store, animation.clone()));
        let mut runtime = self.runtime.borrow_mut();
        let record = match state {
            AnimationPromiseState::Resolved => PromiseRecord {
                generation,
                promise: Rethrown(runtime.PromiseResolve(&wrapper))?,
                settle: None,
            },
            AnimationPromiseState::Pending | AnimationPromiseState::Rejected => {
                let capability = runtime.NewPromiseCapability().map_err(|exception| {
                    IDLException::Script(ScriptException {
                        thrown: None,
                        exception: Some(exception),
                    })
                })?;
                let mut record = PromiseRecord {
                    generation,
                    promise: capability.promise.clone(),
                    settle: Some((capability.resolve, capability.reject.clone())),
                };
                if state == AnimationPromiseState::Rejected {
                    record.settle = None;
                    let reason = self.store.Exception("AbortError", "The user aborted a request.");
                    let _ = runtime.CallValue(
                        &HostValue::JavaScriptFunction(capability.reject),
                        &HostValue::default(),
                        &[reason],
                    );
                }
                record
            }
        };
        let _ = runtime.MarkPromiseHandled(&record.promise);
        let promise = record.promise.clone();
        *animation.Promise(kind).borrow_mut() = Some(record);
        Ok(promise)
    }

    fn EffectId(&self, effect: Option<HostObjectRef>) -> IDLResult<Option<u64>> {
        match effect {
            None => Ok(None),
            Some(object) => Native::<KeyframeEffect, S>(self.store, object.id)
                .map(|effect| Some(effect.engine_id))
                .ok_or_else(|| {
                    IDLException::TypeError("The provided value is not of type 'AnimationEffect'.".into())
                }),
        }
    }
    fn TimelineId(&self, timeline: Option<HostObjectRef>) -> IDLResult<Option<u64>> {
        match timeline {
            None => Ok(None),
            Some(object) => Native::<DocumentTimeline, S>(self.store, object.id)
                .map(|timeline| Some(timeline.engine_id))
                .ok_or_else(|| {
                    IDLException::TypeError(
                        "The provided value is not of type 'AnimationTimeline'.".into(),
                    )
                }),
        }
    }
    fn ElementId(&self, element: Option<HostObjectRef>) -> IDLResult<Option<u64>> {
        match element {
            None => Ok(None),
            Some(object) if self.store.IsElement(object.id) => Ok(Some(object.id)),
            Some(_) => Err(IDLException::TypeError(
                "The provided value is not of type 'Element'.".into(),
            )),
        }
    }
}

/// The neutral keyframe values of `keyframes` on `target`.
fn NeutralValues<S: AnimationStore>(
    store: &S,
    target: Option<u64>,
    keyframes: &[ScriptKeyframe],
) -> Vec<CSSDeclaration> {
    let Some(target) = target else {
        return Vec::new();
    };
    let properties = script_animation::PropertiesNeedingNeutral(keyframes);
    if properties.is_empty() {
        return Vec::new();
    }
    store.UnderlyingValues(target, &properties)
}

fn CompositeOf(composite: idl::CompositeOperation) -> ScriptComposite {
    match composite {
        idl::CompositeOperation::Replace => ScriptComposite::Replace,
        idl::CompositeOperation::Add => ScriptComposite::Add,
        idl::CompositeOperation::Accumulate => ScriptComposite::Accumulate,
    }
}

/// KeyframeEffect::Create (keyframe_effect.cc:61-110): the timing of
/// `options` (TimingInput::Convert), the composite, the keyframes
/// (EffectInput::Convert) and the new engine effect with its wrapper.
fn CreateKeyframeEffect<S: AnimationStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    target: Option<u64>,
    keyframes: &HostValue,
    timing: &TimingInput,
    composite: ScriptComposite,
    pseudo_element: Option<String>,
) -> IDLResult<Rc<KeyframeEffect>> {
    let timing = timing_input::Convert(timing)?;
    let keyframes = ParseKeyframesArgument(runtime, keyframes)?;
    let neutral = NeutralValues(&**store, target, &keyframes);
    let engine_id = Engine(&**store, |script| {
        script.CreateEffect(target, keyframes, neutral, timing, composite)
    })?;
    let effect = EffectNative(&**store, engine_id);
    *effect.pseudo_element.borrow_mut() = pseudo_element;
    Ok(effect)
}

// cpp: third_party/blink/renderer/core/animation/animation.cc
impl<S: AnimationStore> idl::AnimationImpl for AnimationBinding<'_, S> {
    /// Animation::Create(ExecutionContext, effect, timeline)
    /// (animation.cc:378-449): a missing timeline is the Document's, an
    /// explicit null none.
    fn Constructor(
        &mut self,
        effect: Option<HostObjectRef>,
        timeline: Option<Option<HostObjectRef>>,
    ) -> IDLResult<HostObjectRef> {
        let effect = self.EffectId(effect)?;
        let timeline = match timeline {
            None => Some(DOCUMENT_TIMELINE),
            Some(timeline) => self.TimelineId(timeline)?,
        };
        let engine_id = self.Engine(|script| script.CreateAnimation(effect, timeline))?;
        let animation = AnimationNative(&**self.store, engine_id);
        ProcessNotifications(self.store, &mut **self.runtime.borrow_mut());
        Ok(Wrapper(&**self.store, animation))
    }
    fn effect(&self) -> IDLResult<Option<HostObjectRef>> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        let effect = self.Engine(|script| script.AnimationEffect(engine_id))?;
        Ok(effect.map(|effect| Wrapper(&**self.store, EffectNative(&**self.store, effect))))
    }
    fn setEffect(&mut self, value: Option<HostObjectRef>) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        let effect = self.EffectId(value)?;
        self.Mutate(|script| {
            script.SetEffect(engine_id, effect);
            Ok(())
        })
    }
    fn timeline(&self) -> IDLResult<Option<HostObjectRef>> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        let timeline = self.Engine(|script| script.AnimationTimeline(engine_id))?;
        Ok(timeline.map(|timeline| Wrapper(&**self.store, TimelineNative(&**self.store, timeline))))
    }
    fn setTimeline(&mut self, value: Option<HostObjectRef>) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        let timeline = self.TimelineId(value)?;
        self.Mutate(|script| {
            script.SetTimeline(engine_id, timeline);
            Ok(())
        })
    }
    fn startTime(&self) -> IDLResult<Option<f64>> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Engine(|script| script.StartTime(engine_id))
    }
    fn setStartTime(&mut self, value: Option<f64>) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.SetStartTime(engine_id, value))
    }
    fn currentTime(&self) -> IDLResult<Option<f64>> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Engine(|script| script.CurrentTime(engine_id))
    }
    fn setCurrentTime(&mut self, value: Option<f64>) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.SetCurrentTime(engine_id, value))
    }
    fn playbackRate(&self) -> IDLResult<f64> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Engine(|script| script.PlaybackRate(engine_id))
    }
    fn setPlaybackRate(&mut self, value: f64) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.SetPlaybackRate(engine_id, value))
    }
    fn playState(&self) -> IDLResult<idl::AnimationPlayState> {
        use script_animation::ScriptPlayState as P;
        let engine_id = self.AnimationReceiver()?.engine_id;
        Ok(match self.Engine(|script| script.PlayState(engine_id))? {
            P::Idle => idl::AnimationPlayState::Idle,
            P::Pending => idl::AnimationPlayState::Pending,
            P::Running => idl::AnimationPlayState::Running,
            P::Paused => idl::AnimationPlayState::Paused,
            P::Finished => idl::AnimationPlayState::Finished,
        })
    }
    fn replaceState(&self) -> IDLResult<idl::ReplaceState> {
        Ok(if self.AnimationReceiver()?.persisted.get() {
            idl::ReplaceState::Persisted
        } else {
            idl::ReplaceState::Active
        })
    }
    fn pending(&self) -> IDLResult<bool> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Engine(|script| script.Pending(engine_id))
    }
    /// Animation::commitStyles (animation.cc:3834-3912) writes the
    /// animated values into the target's inline style; the CSSOM inline
    /// declaration write is the CSS area's and is not handed off yet.
    fn commitStyles(&mut self) -> IDLResult<()> {
        self.AnimationReceiver()?;
        Err(IDLException::DOM(
            "NotSupportedError",
            "Animation.commitStyles is not supported.",
        ))
    }
    fn finish(&mut self) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.Finish(engine_id))
    }
    fn play(&mut self) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.Play(engine_id))
    }
    fn pause(&mut self) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.Pause(engine_id))
    }
    fn reverse(&mut self) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.Reverse(engine_id))
    }
    fn updatePlaybackRate(&mut self, playback_rate: f64) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.UpdatePlaybackRate(engine_id, playback_rate))
    }
    /// Animation::persist (animation.cc:3816-3827).
    fn persist(&mut self) -> IDLResult<()> {
        self.AnimationReceiver()?.persisted.set(true);
        Ok(())
    }
    fn id(&self) -> IDLResult<webapi_bindings::idl::DOMString> {
        Ok(webapi_bindings::idl::DOMString::Text(
            self.AnimationReceiver()?.id.borrow().clone(),
        ))
    }
    fn setId(&mut self, value: webapi_bindings::idl::DOMString) -> IDLResult<()> {
        *self.AnimationReceiver()?.id.borrow_mut() = value.ToText();
        Ok(())
    }
    fn cancel(&mut self) -> IDLResult<()> {
        let engine_id = self.AnimationReceiver()?.engine_id;
        self.Mutate(|script| script.Cancel(engine_id))
    }
    fn finished(&self) -> IDLResult<HostValue> {
        self.PromiseOf(AnimationPromiseKind::Finished)
    }
    fn ready(&self) -> IDLResult<HostValue> {
        self.PromiseOf(AnimationPromiseKind::Ready)
    }
}

/// A finite number, or `undefined`-free double for a dictionary value.
fn Number(value: f64) -> HostValue {
    HostValue::Number(value)
}

// cpp: third_party/blink/renderer/core/animation/animation_effect.cc
impl<S: AnimationStore> idl::AnimationEffectImpl for AnimationBinding<'_, S> {
    /// AnimationEffect::getTiming -> Timing::ConvertToEffectTiming
    /// (timing.cc:76-100): the specified values.
    fn getTiming(&mut self) -> IDLResult<idl::EffectTiming> {
        let engine_id = self.EffectReceiver()?.engine_id;
        let timing = self
            .Engine(|script| script.EffectTiming(engine_id).cloned())?
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        Ok(idl::EffectTiming {
            delay: Number(timing.start_delay),
            endDelay: Number(timing.end_delay),
            fill: timing_input::FillModeEnum(timing.fill_mode),
            iterationStart: timing.iteration_start,
            iterations: timing.iteration_count,
            duration: match timing.iteration_duration {
                Some(duration) => Number(duration),
                None => HostValue::String("auto".into()),
            },
            direction: timing_input::PlaybackDirectionEnum(timing.direction),
            easing: webapi_bindings::idl::DOMString::Text(timing.timing_function.Serialize()),
        })
    }
    /// AnimationEffect::getComputedTiming -> Timing::getComputedTiming
    /// (timing.cc:139-198): resolved fill and duration, end time, active
    /// duration, local time, progress and current iteration.
    fn getComputedTiming(&mut self) -> IDLResult<idl::ComputedEffectTiming> {
        let engine_id = self.EffectReceiver()?.engine_id;
        let computed = self
            .Engine(|script| script.ComputedTiming(engine_id))?
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        let timing = &computed.timing;
        Ok(idl::ComputedEffectTiming {
            delay: Number(timing.start_delay),
            endDelay: Number(timing.end_delay),
            fill: timing_input::FillModeEnum(computed.resolved_fill),
            iterationStart: timing.iteration_start,
            iterations: timing.iteration_count,
            duration: Number(computed.duration),
            direction: timing_input::PlaybackDirectionEnum(timing.direction),
            easing: webapi_bindings::idl::DOMString::Text(timing.timing_function.Serialize()),
            endTime: Some(computed.end_time),
            activeDuration: Some(computed.active_duration),
            localTime: Some(computed.local_time),
            progress: Some(computed.progress),
            currentIteration: Some(computed.current_iteration),
        })
    }
    /// AnimationEffect::updateTiming (animation_effect.cc): TimingInput::
    /// Update, then the owning animation is invalidated.
    fn updateTiming(&mut self, timing: idl::OptionalEffectTiming) -> IDLResult<()> {
        let engine_id = self.EffectReceiver()?.engine_id;
        let mut current = self
            .Engine(|script| script.EffectTiming(engine_id).cloned())?
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        let input = TimingInput::FromOptionalEffectTiming(&timing);
        if !timing_input::Update(&mut current, &input)? {
            return Ok(());
        }
        self.Mutate(|script| {
            script.SetEffectTiming(engine_id, current);
            Ok(())
        })
    }
}

/// The IDL value of an optional keyframe member.
fn OptionalNumber(value: Option<f64>) -> HostValue {
    value.map_or(HostValue::Null(javascript::javascript_runtime::JavaScriptNull), HostValue::Number)
}

// cpp: third_party/blink/renderer/core/animation/keyframe_effect.cc
impl<S: AnimationStore> idl::KeyframeEffectImpl for AnimationBinding<'_, S> {
    /// KeyframeEffect::Create(script_state, element, keyframes, options)
    /// (keyframe_effect.cc:61-110).
    fn Constructor(
        &mut self,
        target: Option<HostObjectRef>,
        keyframes: HostValue,
        options: Option<HostValue>,
    ) -> IDLResult<HostObjectRef> {
        let target = self.ElementId(target)?;
        let (timing, composite, pseudo_element) = match &options {
            None | Some(HostValue::Undefined(_)) => {
                (TimingInput::default(), ScriptComposite::Replace, None)
            }
            Some(HostValue::Number(duration)) => {
                (TimingInput::FromDuration(*duration), ScriptComposite::Replace, None)
            }
            Some(record) => {
                let ctx = webapi_bindings::idl::IDLContext {
                    interface: "KeyframeEffect",
                    member: "constructor",
                    operation: IDLOperation::Construct,
                    argument: 3,
                    type_name: "KeyframeEffectOptions",
                };
                let options = <idl::KeyframeEffectOptions as webapi_bindings::idl::FromIDLValue>::FromIDLValue(record, &ctx)?;
                (
                    TimingInput::FromKeyframeEffectOptions(&options),
                    CompositeOf(options.composite),
                    options.pseudoElement.map(|pseudo| pseudo.ToText()),
                )
            }
        };
        let effect = CreateKeyframeEffect(
            self.store,
            &mut **self.runtime.borrow_mut(),
            target,
            &keyframes,
            &timing,
            composite,
            pseudo_element,
        )?;
        Ok(Wrapper(&**self.store, effect))
    }
    /// KeyframeEffect::Create(script_state, source) (keyframe_effect.cc:
    /// 112-120): a copy of `source`'s target, keyframes, timing and
    /// composite.
    fn Constructor_1(&mut self, source: HostObjectRef) -> IDLResult<HostObjectRef> {
        let source = Native::<KeyframeEffect, S>(self.store, source.id).ok_or_else(|| {
            IDLException::TypeError("The provided value is not of type 'KeyframeEffect'.".into())
        })?;
        let source_id = source.engine_id;
        let engine_id = self
            .Engine(|script| {
                let target = script.EffectTarget(source_id);
                let keyframes = script.EffectKeyframes(source_id)?.to_vec();
                let timing = script.EffectTiming(source_id)?.clone();
                let composite = script.EffectComposite(source_id)?;
                Some((target, keyframes, timing, composite))
            })?
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        let (target, keyframes, timing, composite) = engine_id;
        let neutral = NeutralValues(&**self.store, target, &keyframes);
        let engine_id = self.Engine(|script| {
            script.CreateEffect(target, keyframes, neutral, timing, composite)
        })?;
        let effect = EffectNative(&**self.store, engine_id);
        *effect.pseudo_element.borrow_mut() = source.pseudo_element.borrow().clone();
        Ok(Wrapper(&**self.store, effect))
    }
    fn target(&self) -> IDLResult<Option<HostObjectRef>> {
        let engine_id = self.EffectReceiver()?.engine_id;
        Ok(self
            .Engine(|script| script.EffectTarget(engine_id))?
            .map(|id| HostObjectRef { id }))
    }
    fn setTarget(&mut self, value: Option<HostObjectRef>) -> IDLResult<()> {
        let engine_id = self.EffectReceiver()?.engine_id;
        let target = self.ElementId(value)?;
        let keyframes = self
            .Engine(|script| script.EffectKeyframes(engine_id).map(<[_]>::to_vec))?
            .unwrap_or_default();
        let neutral = NeutralValues(&**self.store, target, &keyframes);
        self.Mutate(|script| {
            script.SetEffectKeyframes(engine_id, keyframes, neutral);
            script.SetEffectTarget(engine_id, target);
            Ok(())
        })
    }
    fn pseudoElement(&self) -> IDLResult<Option<webapi_bindings::idl::DOMString>> {
        Ok(self
            .EffectReceiver()?
            .pseudo_element
            .borrow()
            .clone()
            .map(webapi_bindings::idl::DOMString::Text))
    }
    /// KeyframeEffect::setPseudoElement: only null is supported (Rechrom's
    /// effects target elements).
    fn setPseudoElement(&mut self, value: Option<webapi_bindings::idl::DOMString>) -> IDLResult<()> {
        let effect = self.EffectReceiver()?;
        match value {
            None => {
                *effect.pseudo_element.borrow_mut() = None;
                Ok(())
            }
            Some(value) => Err(IDLException::DOM(
                "SyntaxError",
                format!("A valid pseudo-selector must be null or start with ::. '{}' is not supported.", value.ToText()),
            )),
        }
    }
    fn composite(&self) -> IDLResult<idl::CompositeOperation> {
        let engine_id = self.EffectReceiver()?.engine_id;
        Ok(match self.Engine(|script| script.EffectComposite(engine_id))? {
            Some(ScriptComposite::Add) => idl::CompositeOperation::Add,
            Some(ScriptComposite::Accumulate) => idl::CompositeOperation::Accumulate,
            _ => idl::CompositeOperation::Replace,
        })
    }
    fn setComposite(&mut self, value: idl::CompositeOperation) -> IDLResult<()> {
        let engine_id = self.EffectReceiver()?.engine_id;
        self.Engine(|script| script.SetEffectComposite(engine_id, CompositeOf(value)))
    }
    /// KeyframeEffect::getKeyframes (keyframe_effect.cc:228-276): per
    /// keyframe its offset, computed offset, easing, composite and the
    /// property values by IDL attribute name.
    fn getKeyframes(&mut self) -> IDLResult<Vec<HostValue>> {
        let engine_id = self.EffectReceiver()?.engine_id;
        let keyframes = self
            .Engine(|script| script.EffectKeyframes(engine_id).map(<[_]>::to_vec))?
            .unwrap_or_default();
        let offsets = script_animation::ComputedOffsets(&keyframes);
        Ok(keyframes
            .iter()
            .zip(offsets)
            .map(|(keyframe, computed)| {
                let mut fields = vec![
                    ("offset".to_owned(), OptionalNumber(keyframe.offset)),
                    ("computedOffset".to_owned(), HostValue::Number(computed)),
                    (
                        "easing".to_owned(),
                        HostValue::String(keyframe.easing.Serialize()),
                    ),
                    (
                        "composite".to_owned(),
                        HostValue::String(
                            match keyframe.composite {
                                None => "auto",
                                Some(ScriptComposite::Replace) => "replace",
                                Some(ScriptComposite::Add) => "add",
                                Some(ScriptComposite::Accumulate) => "accumulate",
                            }
                            .into(),
                        ),
                    ),
                ];
                for (css, value) in &keyframe.properties {
                    fields.push((
                        crate::effect_input::CSSPropertyToKeyframeAttribute(css),
                        HostValue::String(value.clone()),
                    ));
                }
                HostValue::Record(fields)
            })
            .collect())
    }
    /// KeyframeEffect::setKeyframes (keyframe_effect.cc:278-300).
    fn setKeyframes(&mut self, keyframes: HostValue) -> IDLResult<()> {
        let engine_id = self.EffectReceiver()?.engine_id;
        let keyframes = ParseKeyframesArgument(&mut **self.runtime.borrow_mut(), &keyframes)?;
        let target = self.Engine(|script| script.EffectTarget(engine_id))?;
        let neutral = NeutralValues(&**self.store, target, &keyframes);
        self.Mutate(|script| {
            script.SetEffectKeyframes(engine_id, keyframes, neutral);
            Ok(())
        })
    }
}

// cpp: third_party/blink/renderer/core/animation/animation_timeline.cc,
// document_timeline.cc
impl<S: AnimationStore> idl::AnimationTimelineImpl for AnimationBinding<'_, S> {
    /// AnimationTimeline::currentTime: the timeline's time in milliseconds
    /// (unresolved while inactive).
    fn currentTime(&self) -> IDLResult<Option<f64>> {
        let engine_id = self.TimelineReceiver()?.engine_id;
        self.Engine(|script| script.TimelineCurrentTime(engine_id))
    }
    /// AnimationTimeline::duration: null for a document timeline.
    fn duration(&self) -> IDLResult<Option<f64>> {
        self.TimelineReceiver()?;
        Ok(None)
    }
}

impl<S: AnimationStore> idl::DocumentTimelineImpl for AnimationBinding<'_, S> {
    /// DocumentTimeline::Create (document_timeline.cc:79-88): a timeline
    /// whose zero is `originTime` after the Document's.
    fn Constructor(&mut self, options: idl::DocumentTimelineOptions) -> IDLResult<HostObjectRef> {
        let origin = options.originTime;
        let engine_id = self.Engine(|script| script.CreateTimeline(origin))?;
        Ok(Wrapper(&**self.store, TimelineNative(&**self.store, engine_id)))
    }
}

// ------------------------------------------------------------ routing

/// Which generated interface a native receiver implements, most derived
/// first.
fn ReceiverInterfaces<S: AnimationStore>(store: &S, id: u64) -> Option<&'static [&'static str]> {
    let object = store.ScriptObject(id)?;
    let any = object.AsAny();
    if any.is::<Animation>() {
        Some(&["Animation"])
    } else if any.is::<KeyframeEffect>() {
        Some(&["KeyframeEffect", "AnimationEffect"])
    } else if any.is::<DocumentTimeline>() {
        Some(&["DocumentTimeline", "AnimationTimeline"])
    } else {
        None
    }
}

/// Whether wrapper `id` of the store implements `interface` (the generated
/// receiver brand checks).
pub fn Implements<S: AnimationStore>(store: &S, id: u64, interface: &str) -> Option<bool> {
    if !ANIMATION_INTERFACES.contains(&interface) {
        return None;
    }
    Some(ReceiverInterfaces(store, id).is_some_and(|interfaces| interfaces.contains(&interface)))
}

fn DeclaresMember(interface: &str, member: &str) -> bool {
    let entry = match interface {
        "Animation" => &idl::Animation_INTERFACE,
        "AnimationEffect" => &idl::AnimationEffect_INTERFACE,
        "KeyframeEffect" => &idl::KeyframeEffect_INTERFACE,
        "AnimationTimeline" => &idl::AnimationTimeline_INTERFACE,
        "DocumentTimeline" => &idl::DocumentTimeline_INTERFACE,
        _ => return false,
    };
    entry.Member(member).is_some()
}

/// Run one generated member on its declaring interface.
fn RunMember<S: AnimationStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    receiver: u64,
    interfaces: &[&str],
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> HostResult {
    let _trace = browser_tracing::span("animation", "WebAnimations.Member");
    let mut binding = AnimationBinding {
        store,
        runtime: RefCell::new(runtime),
        receiver,
    };
    for interface in interfaces {
        if operation != IDLOperation::Construct && !DeclaresMember(interface, member) {
            continue;
        }
        let result = match *interface {
            "Animation" => idl::DispatchAnimation(&mut binding, operation, member, arguments),
            "AnimationEffect" => idl::DispatchAnimationEffect(&mut binding, operation, member, arguments),
            "KeyframeEffect" => idl::DispatchKeyframeEffect(&mut binding, operation, member, arguments),
            "AnimationTimeline" => idl::DispatchAnimationTimeline(&mut binding, operation, member, arguments),
            "DocumentTimeline" => idl::DispatchDocumentTimeline(&mut binding, operation, member, arguments),
            _ => None,
        };
        if let Some(result) = result.filter(|result| result.handled) {
            return result;
        }
    }
    IllegalInvocation()
}

/// The generated members of this area on the Window store's wrappers
/// (getters, setters, operations) and its constructors, prepared as a
/// continuation with the realm runtime. `local` resolves a receiver to its
/// wrapper id in the store's namespace.
pub fn PrepareAnimationMember<S: AnimationStore>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    let (receiver, interfaces, operation, member, arguments): (
        u64,
        &'static [&'static str],
        IDLOperation,
        String,
        Vec<HostValue>,
    ) = match GeneratedCall::Read(call)? {
        GeneratedCall::Construct { interface, arguments }
            if matches!(interface, "Animation" | "KeyframeEffect" | "DocumentTimeline") =>
        {
            let interfaces: &'static [&'static str] = match interface {
                "Animation" => &["Animation"],
                "KeyframeEffect" => &["KeyframeEffect"],
                _ => &["DocumentTimeline"],
            };
            (0, interfaces, IDLOperation::Construct, "constructor".into(), arguments.to_vec())
        }
        GeneratedCall::Getter {
            receiver,
            interface,
            member,
        } if ANIMATION_INTERFACES.contains(&interface) => {
            let id = local(receiver)?;
            (id, ReceiverInterfaces(&**store, id)?, IDLOperation::Get, member.into(), Vec::new())
        }
        GeneratedCall::Setter {
            receiver,
            interface,
            member,
            value,
        } if ANIMATION_INTERFACES.contains(&interface) => {
            let id = local(receiver)?;
            (
                id,
                ReceiverInterfaces(&**store, id)?,
                IDLOperation::Set,
                member.into(),
                vec![value.clone()],
            )
        }
        GeneratedCall::Operation {
            receiver,
            member,
            arguments,
        } if !member.starts_with("__") => {
            let id = local(receiver)?;
            let interfaces = ReceiverInterfaces(&**store, id)?;
            if !interfaces.iter().any(|interface| DeclaresMember(interface, member)) {
                return None;
            }
            (id, interfaces, IDLOperation::Call, member.into(), arguments.to_vec())
        }
        _ => return None,
    };
    let owner = store.clone();
    Some(Box::new(move |runtime| {
        RunMember(&owner, runtime, receiver, interfaces, operation, &member, &arguments)
    }))
}

// ------------------------------------------------------------ the DOM
// area's members

/// Animatable::animate (animatable.cc:48-118): a KeyframeEffect of
/// `element` from `keyframes` and `options` (a duration, or the
/// KeyframeAnimationOptions record), and a new Animation of the options'
/// timeline (the Document's when absent, none for null) that plays at
/// once when it has a timeline (AnimationTimeline::Play).
pub fn Animate<S: AnimationStore>(
    store: &Rc<S>,
    runtime: &mut dyn JavaScriptHostRuntime,
    element: u64,
    keyframes: &HostValue,
    options: &HostValue,
) -> HostResult {
    let _trace = browser_tracing::span("animation", "Animatable.animate");
    let result = (|| -> IDLResult<HostValue> {
        let (timing, composite, pseudo_element, id, timeline) = match options {
            HostValue::Number(duration) => (
                TimingInput::FromDuration(*duration),
                ScriptComposite::Replace,
                None,
                String::new(),
                None,
            ),
            HostValue::Record(_) => {
                let ctx = webapi_bindings::idl::IDLContext {
                    interface: "Element",
                    member: "animate",
                    operation: IDLOperation::Call,
                    argument: 2,
                    type_name: "KeyframeAnimationOptions",
                };
                let options =
                    <idl::KeyframeAnimationOptions as webapi_bindings::idl::FromIDLValue>::FromIDLValue(options, &ctx)?;
                (
                    TimingInput::FromKeyframeAnimationOptions(&options),
                    CompositeOf(options.composite),
                    options.pseudoElement.clone().map(|pseudo| pseudo.ToText()),
                    options.id.ToText(),
                    options.timeline,
                )
            }
            _ => (TimingInput::default(), ScriptComposite::Replace, None, String::new(), None),
        };
        let effect = CreateKeyframeEffect(
            store,
            runtime,
            Some(element),
            keyframes,
            &timing,
            composite,
            pseudo_element,
        )?;
        let timeline = match timeline {
            None => Some(DOCUMENT_TIMELINE),
            Some(None) => None,
            Some(Some(object)) => Some(
                Native::<DocumentTimeline, S>(&**store, object.id)
                    .ok_or_else(|| {
                        IDLException::TypeError(
                            "The provided value is not of type 'AnimationTimeline'.".into(),
                        )
                    })?
                    .engine_id,
            ),
        };
        let effect_id = effect.engine_id;
        let engine_id = Engine(&**store, |script| {
            let animation = script.CreateAnimation(Some(effect_id), timeline);
            let played = if timeline.is_some() {
                script.Play(animation)
            } else {
                Ok(())
            };
            (animation, played)
        })?;
        let (engine_id, played) = engine_id;
        let animation = AnimationNative(&**store, engine_id);
        *animation.id.borrow_mut() = id;
        ProcessNotifications(store, runtime);
        played.map_err(MapError)?;
        Ok(HostValue::Object(Wrapper(&**store, animation)))
    })();
    match result {
        Ok(value) => HostResult {
            value,
            ..Default::default()
        },
        Err(error) => error.IntoHostResult(),
    }
}

/// Animatable::getAnimations / DocumentOrShadowRoot::getAnimations
/// (animatable.cc:120-149, document_animations.cc getAnimations): the
/// relevant script animations whose effect targets an element `includes`
/// accepts, in composite order.
pub fn GetAnimations<S: AnimationStore>(store: &Rc<S>, includes: &dyn Fn(u64) -> bool) -> HostResult {
    let animations = Engine(&**store, |script| {
        script
            .Animations()
            .filter(|(id, target)| target.is_some_and(|target| includes(target)) && script.IsRelevant(*id))
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let values = animations
        .into_iter()
        .map(|id| HostValue::Object(Wrapper(&**store, AnimationNative(&**store, id))))
        .collect();
    HostResult {
        value: HostValue::Array(values),
        ..Default::default()
    }
}

/// DocumentAnimation::timeline (document_animation.h): the Document's
/// DocumentTimeline wrapper ([SameObject]).
pub fn DocumentTimelineWrapper<S: AnimationStore>(store: &Rc<S>) -> HostResult {
    if store.AnimationState().Host().is_none() {
        return IllegalInvocation();
    }
    let timeline = TimelineNative(&**store, DOCUMENT_TIMELINE);
    HostResult {
        value: HostValue::Object(Wrapper(&**store, timeline)),
        ..Default::default()
    }
}
