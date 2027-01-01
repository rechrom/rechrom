//! LocalDOMWindow (core/frame/local_dom_window.cc): one Document's Window,
//! its per-frame script services (task turns, microtask checkpoints,
//! ScriptController::ExecuteScriptInMainWorld, scripted animations, resize
//! and intersection observer delivery, scroll events, the owner element's
//! load event) and the realm setup each Window gets
//! (core/loader/document_loader.cc InitializeWindow / ShouldReuseDOMWindow,
//! bindings/core/v8/local_window_proxy.cc Initialize). The Window reaches its
//! LocalFrame only through `DOMWindowFrame` (LocalDOMWindow::GetFrame); the
//! Agent (`crate::window_agent::WindowAgent`) creates every Window, the
//! main frame's and each child frame's, through one InitializeWindow path;
//! the realm steps below are its private steps.
use crate::dynamic_scripts::DynamicScriptTasks;
use crate::navigation_window::NavigationWindowEnvironment;
use crate::script_scheduler::{LifecycleEventType, ScriptLoadClient, ScriptScheduler};
use crate::window_agent::WindowAgent;
use crate::window_interaction::{HostRuntimeFocusTurn, WindowInteraction};
use crate::window_proxy::WindowProxyManager;
use document_contracts::IDocumentEngine;
use javascript::javascript_runtime::{
    JavaScriptException, JavaScriptHostRuntime, JavaScriptRealm, JavaScriptResult,
    JavaScriptRuntime, WeakJavaScriptRealm,
};
use javascript::script_engine::{ScriptEngine, ScriptExecutor, ScriptExecutorHandle};
use loader::fetch::xhr_transport::{SharedXMLHttpRequestTransport, XMLHttpRequestTransport};
use loader::network::URLRequest;
use navigation_history::FrameLoadType;
use std::{
    cell::{Cell, RefCell},
    io,
    rc::{Rc, Weak},
    time::Instant,
};
use webapi::dom_bindings::DOMBindingsHost;
use webapi::realm_global::WindowPerformanceTiming;
use webapi::web_api_engine::{WebApiEffect, WebApiEngine, WebApiMutation};

// Kept: LocalDOMWindow::GetFrame() upward facet (core/frame/local_dom_window.h
// GetFrame); LocalFrame lives in the browser assembly, above this crate.
/// The LocalFrame a Window belongs to, as the Window reaches it: the frame's
/// navigation entry, its view (scroll, autoscroll, visual updates), the
/// Document mutation and animation owners the frame routes, and its
/// LocalFrameClient's commit notice and error report. The frame's
/// FrameLoader is reached directly (`loader::FrameLoader`).
pub trait DOMWindowFrame {
    /// LocalFrame::IsMainFrame (frame.h): the frame has no parent, so its
    /// Window gets the Agent's main realm.
    fn IsMainFrame(&self) -> bool;
    /// LocalFrame::StartNavigation (FrameLoader::StartNavigation's head):
    /// a navigation the Window's script, Location or Navigation API asked
    /// for, with the FrameLoadRequest it came from when there is one.
    fn StartNavigation(
        &self,
        from: Option<&Rc<interaction::embedder::navigation::FrameLoadRequest>>,
        request: URLRequest,
        load: FrameLoadType,
    );
    /// LocalFrame::ScheduleVisualUpdate (local_frame.cc): the Window changed
    /// something the next lifecycle must see.
    fn ScheduleVisualUpdate(&self);
    /// A DOM mutation of the Window's Document through the frame's resource
    /// clients (ImageLoader, connected-subtree discovery, render-blocking
    /// processing; Node::InsertedInto), lending `turn` to a removal's focus
    /// step (container_node.cc:982).
    fn ApplyDOMMutation(
        &self,
        mutation: &dom::dom_mutation::DOMMutation,
        turn: Option<&mut dyn dom::node_removal_observer::MutationFocusTurn>,
    ) -> Result<(), dom::error::DOMException>;
    /// DocumentAnimations::UpdateAnimationTimingForAnimationFrame for the
    /// Window's Document (ScriptedAnimationController's animation tick).
    fn TickAnimations(&self, monotonic_time_ms: f64);
    /// LocalFrameView's layout viewport ScrollableArea::SetScrollOffset for
    /// the Document element (history scroll restoration).
    fn ScrollDocumentElementTo(&self, root: u64, offset: [f32; 2]);
    /// LocalFrameView::ProcessUrlFragment for same-document navigation.
    /// A Navigation API probe updates :target without installing an anchor.
    fn ProcessUrlFragment(
        &self,
        url: &str,
        invocation: Option<&dyn interaction::script::ScriptInvocation>,
    ) -> bool;
    /// AutoscrollController::StopAutoscroll for a same-document navigation.
    fn StopAutoscroll(&self);
    /// LocalFrameClient::DidUpdateDocumentURL / the frame's URL facts after
    /// a same-document URL change.
    fn DidUpdateDocumentURL(&self, url: String);
    /// LocalFrameClient::DidFinishSameDocumentNavigation.
    fn DidFinishNavigation(&self);
    /// RenderFrameImpl::DidCommitNavigation's notice for a same-document
    /// commit of `url` (DocumentLoader::CommitSameDocumentNavigation's
    /// DidCommitProvisionalLoad stage), through the frame's LocalFrameClient.
    fn DidCommitSameDocumentURL(&self, url: &str);
    /// LocalFrameClient's script error report (the console message of an
    /// uncaught exception, MainThreadDebugger::ExceptionThrown).
    fn ReportScriptError(&self, error: &JavaScriptException);
}

/// The realm handle a Window holds. A child frame's Window owns its child
/// realm (ScriptController's child context); the main frame's Window's realm
/// is the Agent ScriptEngine's main realm, which the Window only binds
/// weakly so a retired Window never keeps its replaced global alive.
pub(crate) enum WindowRealm {
    Held(JavaScriptRealm),
    Weak(WeakJavaScriptRealm),
}

impl WindowRealm {
    fn Upgrade(&self) -> Option<JavaScriptRealm> {
        match self {
            Self::Held(realm) => Some(realm.clone()),
            Self::Weak(realm) => realm.Upgrade(),
        }
    }
}

/// One Document's LocalDOMWindow (core/frame/local_dom_window.h), reached
/// as LocalFrame::DomWindow(): its WebAPI engine, script executor and realm,
/// Document, interaction services, navigation environment (Location,
/// History, Navigation API), performance timeline and connected-resource
/// discovery. The main frame's Window and every child frame's Window are
/// this type, created only by `WindowAgent::InitializeWindow`.
pub struct LocalDOMWindow {
    pub(crate) self_: Weak<Self>,
    pub web_api: WebApiEngine,
    pub executor: ScriptExecutorHandle,
    pub(crate) realm: WindowRealm,
    pub document: Rc<dyn IDocumentEngine>,
    pub credentialless: bool,
    pub interaction: Rc<WindowInteraction>,
    pub navigation: Rc<NavigationWindowEnvironment>,
    /// The Window's performance timeline (WindowPerformance's time origin).
    pub performance_timing: Rc<WindowPerformanceTiming>,
    pub connected: Rc<document_resources::ConnectedResourceDiscovery>,
    /// The frame's WindowProxyManager (stable across Document commits).
    pub proxy: Rc<WindowProxyManager>,
    pub(crate) dynamic: RefCell<Option<Rc<DynamicScriptTasks>>>,
    pub(crate) script_client: RefCell<Rc<RefCell<dyn ScriptLoadClient>>>,
    pub(crate) script: Weak<RefCell<ScriptEngine>>,
    pub(crate) agent: Weak<WindowAgent>,
    pub(crate) frame: Weak<dyn DOMWindowFrame>,
    /// LocalDOMWindow::Reset / FrameDestroyed ran, or a successor Window of
    /// the same frame took over this Window's global (the reuse branch).
    pub(crate) retired: Cell<bool>,
    pub(crate) resize_pending: Cell<bool>,
}

/// Which consumer receives the completion of a script task.
pub enum EvaluationMode {
    Script,
    #[cfg(feature = "inspector")]
    Inspector { await_promise: bool },
}

impl loader::ModuleTaskClient for LocalDOMWindow {
    fn FlushTasks(&self) {
        LocalDOMWindow::FlushTasks(self);
    }

    fn PerformMicrotaskCheckpoint(&self) {
        // Resume host-deferred import() promises after a completed module step.
        LocalDOMWindow::PerformMicrotaskCheckpoint(self);
    }
}

impl LocalDOMWindow {
    /// LocalDOMWindow::GetFrame: the frame while this Window is its current
    /// Window.
    pub fn Frame(&self) -> Option<Rc<dyn DOMWindowFrame>> {
        if self.retired.get() {
            return None;
        }
        self.frame.upgrade()
    }

    /// The Window is its frame's current Window (not reset or replaced).
    pub fn IsCurrent(&self) -> bool {
        !self.retired.get()
    }

    /// The Agent this Window belongs to.
    pub fn Agent(&self) -> Option<Rc<WindowAgent>> {
        self.agent.upgrade()
    }

    /// The Window's realm (its ScriptState's context), while it is alive.
    pub fn Realm(&self) -> Option<JavaScriptRealm> {
        self.realm.Upgrade()
    }

    fn Script(&self) -> Option<Rc<RefCell<ScriptEngine>>> {
        self.script.upgrade()
    }

    /// The script client the Window's parser and dynamic scripts report to
    /// (the frame's ScriptLoadClient).
    pub fn ScriptLoadClient(&self) -> Rc<RefCell<dyn ScriptLoadClient>> {
        self.script_client.borrow().clone()
    }

    pub fn SetScriptLoadClient(&self, client: Rc<RefCell<dyn ScriptLoadClient>>) {
        *self.script_client.borrow_mut() = client;
    }

    /// LocalFrameClient's error report for an exception of this Window.
    pub fn ReportScriptError(&self, error: &JavaScriptException) {
        if let Some(frame) = self.frame.upgrade() {
            frame.ReportScriptError(error);
        }
    }

    /// Lend this Window's realm, inside the Agent's runtime, to `run`
    /// (a native task's invocation scope).
    pub fn WithHostRuntime(
        &self,
        run: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime),
    ) -> io::Result<()> {
        let script = self
            .Script()
            .ok_or_else(|| io::Error::other("Window Agent destroyed"))?;
        let realm = self
            .Realm()
            .ok_or_else(|| io::Error::other("Window realm destroyed"))?;
        let mut script = script.borrow_mut();
        script
            .RuntimeMut()
            .WithHostRuntime(&realm, run)
            .map_err(|error| io::Error::other(error.message))
    }

    /// The parser services the Loader's script pipeline uses for this
    /// Window's Document.
    pub fn LoaderServices(&self) -> crate::ParserClient {
        crate::ParserClient::Window {
            window: self.self_.clone(),
            // Listener exceptions are reported through the runtime at the
            // listener boundary (JSBasedEventListener::Invoke).
            pending_host_errors: None,
        }
    }

    /// DocumentLoader::InitializeWindow's navigation state for the committed
    /// Document, run in this Window's realm.
    pub fn InitializeNavigation(
        &self,
        loader: Rc<loader::document_loader::DocumentLoaderNavigationState>,
    ) {
        self.navigation
            .InitializeCommittedInWindow(loader, &*self.executor);
    }

    // --- Media and environment (LocalDOMWindow / LocalFrame setters) ---

    pub fn SetURL(&self, url: String) {
        self.web_api.ApplyMutation(WebApiMutation::SetURL(url));
    }
    pub fn SetScreenInfo(&self, info: display_values::ScreenInfo) {
        self.web_api.ApplyMutation(WebApiMutation::SetScreenInfo(info));
    }
    pub fn SetPreferredColorScheme(&self, preference: style::PreferredColorScheme) {
        self.web_api
            .ApplyMutation(WebApiMutation::SetPreferredColorScheme(preference));
    }
    pub fn SetForcedColors(
        &self,
        forced_colors: style::media_queries::forced_colors::ForcedColors,
    ) {
        self.web_api
            .ApplyMutation(WebApiMutation::SetForcedColors(forced_colors));
    }
    /// The frame's viewport and device scale (LocalFrameView resize).
    pub fn ResizeViewport(&self, width: f64, height: f64, effective_scale: f64) {
        self.web_api.ApplyMutation(WebApiMutation::SetViewport {
            width,
            height,
            scale: effective_scale,
        });
    }
    pub fn SetBeginFrameSource(
        &self,
        source: Option<std::sync::Arc<dyn foundation::begin_frame::BeginFrameSource>>,
    ) {
        self.web_api
            .ApplyMutation(WebApiMutation::SetBeginFrameSource(source));
    }
    pub fn HasPointerRawUpdateEventHandlers(&self) -> bool {
        self.web_api
            .EventListenerInterest()
            .HasPointerRawUpdateEventHandlers()
    }
    pub fn HasPendingAnimationFrames(&self) -> bool {
        self.web_api.HasPendingAnimationFrames()
    }
    /// PendingAnimations::Update's promise notifications settle in a posted
    /// Window task.
    pub fn PostAnimationNotifications(&self) {
        self.web_api.PostAnimationNotifications();
    }
    pub fn NextTaskDeadline(&self, now: Instant) -> Option<Instant> {
        self.web_api.NextTaskDeadline(now)
    }
    /// LocalFrameView::PerformPostLayoutTasks -> FontFaceSetDocument::
    /// DidLayout (local_frame_view.cc:1894-1920) for this Window's Document.
    pub fn FontFaceSetDidLayout(&self) {
        self.web_api.FontFaceSetDidLayout();
    }
    /// LocalFrameView::ClearResizeObserverLimit for this Window.
    pub fn ClearResizeObserverLimit(&self) {
        self.web_api.ClearResizeObserverLimit();
    }
    /// The frame acknowledged a painted lifecycle.
    pub fn DidPaint(&self) {
        self.interaction.DidPaint();
    }

    // --- Tasks and microtasks ---

    fn ScheduleCustomElementBackupReactions(&self) {
        // CustomElementReactionStack::EnqueueToBackupQueue's microtask. A
        // Window whose realm is gone has no microtask queue left to post to.
        let _ = self
            .web_api
            .DOMBindings()
            .borrow_mut()
            .ScheduleCustomElementBackupReactions();
    }

    /// The inline classic scripts a script insertion just prepared run now,
    /// in this Window's realm, with the inserting call's host runtime
    /// (ScriptLoader::PrepareScript's kImmediate branch; see
    /// `DynamicScriptTasks::ExecuteImmediateScripts`).
    pub fn ExecuteImmediateScripts(&self, runtime: &mut dyn JavaScriptHostRuntime) {
        let dynamic = self.dynamic.borrow().clone();
        let Some(dynamic) = dynamic else {
            return;
        };
        if !dynamic.HasImmediateScripts() {
            return;
        }
        let Some(realm) = self.Realm() else {
            return;
        };
        dynamic.ExecuteImmediateScripts(runtime, &realm, &mut |error| {
            self.ReportScriptError(error)
        });
    }

    /// Script-inserted scripts' prepared tasks (ScriptRunner) post to this
    /// Window's task queue.
    pub fn FlushTasks(&self) {
        let dynamic = self.dynamic.borrow().clone();
        if let Some(dynamic) = dynamic {
            dynamic.EnqueuePreparedTasks(self.web_api.WindowBindings(), self.ScriptLoadClient());
        }
    }


    /// The end of a task's script: the microtask checkpoint
    /// (MicrotasksScope / EventLoop::PerformMicrotaskCheckpoint), its
    /// exceptions reported through the frame, then the tasks the turn
    /// registered.
    pub fn PerformMicrotaskCheckpoint(&self) {
        self.ScheduleCustomElementBackupReactions();
        let mut errors = Vec::new();
        if let (Some(script), Some(realm)) = (self.Script(), self.Realm()) {
            let mut script = script.borrow_mut();
            let runtime = script.RuntimeMut();
            runtime.PerformMicrotaskCheckpoint();
            errors = runtime.TakePendingExceptions(&realm);
        }
        for error in &errors {
            self.ReportScriptError(error);
        }
        self.FlushTasks();
    }

    /// One turn of this Window's task queue (timers, posted tasks, message
    /// and idle tasks: EventLoop task selection for this Window's task
    /// runners), followed by the task-end checkpoint.
    pub fn RunTaskTurn(&self, milliseconds: f64) {
        self.ScheduleCustomElementBackupReactions();
        self.FlushTasks();
        if let (Some(script), Some(realm)) = (self.Script(), self.Realm()) {
            let mut script = script.borrow_mut();
            self.web_api.RunTaskTurn(
                script.RuntimeMut(),
                &realm,
                milliseconds,
                &mut |error| self.ReportScriptError(error),
            );
        }
        self.PerformMicrotaskCheckpoint();
    }

    /// ScriptController::ExecuteScriptInMainWorld (script_controller.cc) in
    /// this Window's realm, followed by the microtask checkpoint. The
    /// frame reports direct exceptions for scripts. The inspector
    /// receives its own completion through the protocol.
    pub fn Evaluate(
        &self,
        source: &str,
        source_name: &str,
        mode: EvaluationMode,
    ) -> io::Result<JavaScriptResult> {
        self.ScheduleCustomElementBackupReactions();
        let script = self
            .Script()
            .ok_or_else(|| io::Error::other("Window Agent destroyed"))?;
        let realm = self
            .Realm()
            .ok_or_else(|| io::Error::other("Window realm destroyed"))?;
        let (result, pending) = {
            let mut script = script.borrow_mut();
            let runtime = script.RuntimeMut();
            let result = runtime.Evaluate(&realm, source, source_name);
            // Attach the inspector's rejection handler before the checkpoint
            // reports unhandled rejections. Other promises remain untouched.
            #[cfg(feature = "inspector")]
            if matches!(mode, EvaluationMode::Inspector { await_promise: true })
                && result.exception.is_none()
            {
                let _ = runtime.WithHostRuntime(&realm, &mut |host| {
                    let _ = host.InspectorPromise(&result.value);
                });
            }
            runtime.PerformMicrotaskCheckpoint();
            (result, runtime.TakePendingExceptions(&realm))
        };
        if matches!(mode, EvaluationMode::Script) {
            if let Some(error) = &result.exception {
                self.ReportScriptError(error);
            }
        }
        for error in &pending {
            self.ReportScriptError(error);
        }
        self.FlushTasks();
        Ok(result)
    }

    /// InspectorPageAgent::EvaluateScriptOnNewDocument
    /// (inspector_page_agent.cc): a DevTools new-document script in this
    /// Window's main world, outside any page task, followed by the microtask
    /// checkpoint. Its exceptions are reported through the frame (the
    /// console), never thrown into the page. Errs without running when the
    /// Agent's runtime is already lent to running script (a Document
    /// committed synchronously from inside script): Rechrom cannot enter a
    /// nested evaluation there.
    pub fn EvaluateScriptOnNewDocument(&self, source: &str, source_name: &str) -> io::Result<()> {
        let script = self
            .Script()
            .ok_or_else(|| io::Error::other("Window Agent destroyed"))?;
        if script.try_borrow_mut().is_err() {
            return Err(io::Error::other(
                "the Window's script runtime is in use by running script",
            ));
        }
        self.Evaluate(source, source_name, EvaluationMode::Script).map(|_| ())
    }

    /// ScriptedAnimationController::ServiceScriptedAnimations
    /// (scripted_animation_controller.cc) for this Window: animation-frame
    /// events, then requestAnimationFrame callbacks.
    pub fn ServiceScriptedAnimations(&self, frame_time: Instant) {
        if let (Some(script), Some(realm)) = (self.Script(), self.Realm()) {
            let mut script = script.borrow_mut();
            self.web_api.RunAnimationFrameCallbacks(
                script.RuntimeMut(),
                &realm,
                frame_time,
                &mut |error| self.ReportScriptError(error),
            );
        }
        self.FlushTasks();
    }

    /// LocalFrameView::RunResizeObserverSteps -> NotifyResizeObservers
    /// (local_frame_view.cc:2242-2280, 2744-2763) for this Window: the
    /// callbacks run in this Window's invocation, followed by the microtask
    /// checkpoint.
    pub fn NotifyResizeObservers(&self) -> webapi::dom_bindings::ResizeObserverSteps {
        let mut steps = webapi::dom_bindings::ResizeObserverSteps::Settled;
        let _ = self.WithHostRuntime(&mut |runtime| {
            steps = self.web_api.NotifyResizeObservers(runtime);
        });
        if steps == webapi::dom_bindings::ResizeObserverSteps::Delivered {
            self.PerformMicrotaskCheckpoint();
        }
        steps
    }

    /// One IntersectionObserverController task (kInternalIntersectionObserver)
    /// delivering to this Window: `deliver` runs with this Window's
    /// invocation lent to the observer callbacks, then the checkpoint.
    pub fn RunIntersectionTask(&self, deliver: &mut dyn FnMut()) {
        let _ = self.WithHostRuntime(&mut |runtime| {
            self.web_api.WithObserverRuntime(runtime, || deliver());
        });
        self.PerformMicrotaskCheckpoint();
    }

    /// Document::DidChangeVisibilityState (core/dom/document.cc). Both
    /// events bubble from the Document after the Page has changed state.
    pub fn DispatchVisibilityChange(&self) {
        use dom::document_parser_lifecycle::DocumentLoadEventProgress;
        use interaction::events::{Event, EventRef};
        let target = {
            let owner = self.document.borrow();
            let doc = owner.GetDocument();
            if doc.LoadEventProgress() >= DocumentLoadEventProgress::UnloadVisibilityChangeInProgress {
                return;
            }
            doc.Node(doc.Root()).Id()
        };
        let document = self.document.Handle();
        let _ = self.WithHostRuntime(&mut |runtime| {
            self.interaction.WithScriptRuntime(runtime, |engine| {
                for name in ["visibilitychange", "webkitvisibilitychange"] {
                    let clock = engine.Query().EventClock();
                    let event = EventRef::new(Event::CreateBubble(name, clock.as_ref()));
                    engine.DispatchNativeDOMEvent(event, target, &document);
                }
            });
        });
        self.PerformMicrotaskCheckpoint();
    }

    // Document::EnqueueResizeEvent (core/dom/document.cc:6678-6682).
    // One per-frame event, owned by the Window that was actually resized.
    pub fn EnqueueResizeEvent(&self) {
        if !self.resize_pending.replace(true) {
            if let Some(frame) = self.Frame() {
                frame.ScheduleVisualUpdate();
            }
        }
    }

    pub fn DispatchResizeEvent(&self) -> bool {
        use interaction::events::{Event, EventRef};
        if !self.resize_pending.take() || !self.IsCurrent() {
            return false;
        }
        let document = self.document.Handle();
        let _ = self.WithHostRuntime(&mut |runtime| {
            self.interaction.WithScriptRuntime(runtime, |engine| {
                let clock = engine.Query().EventClock();
                let event = EventRef::new(Event::CreateWithType("resize", clock.as_ref()));
                // Interaction's native target 0 is the LocalDOMWindow.
                engine.DispatchNativeDOMEvent(event, 0, &document);
            });
        });
        self.PerformMicrotaskCheckpoint();
        true
    }

    pub fn DispatchVisualViewportEvents(&self, resize: bool, scroll: bool) {
        let dispatch = self.web_api.DOMBindings().borrow().VisualViewportDispatch(resize, scroll);
        let _ = self.WithHostRuntime(&mut |runtime| dispatch(runtime));
        self.PerformMicrotaskCheckpoint();
    }

    /// ScriptedAnimationController::DispatchEvents for this Window's
    /// Document's queued scroll events (Document::EnqueueScrollEventForNode,
    /// core/dom/document.cc; scripted_animation_controller.cc): each target
    /// still in the Document receives its scroll event in this Window's
    /// realm, then the checkpoint. Returns whether any event was queued.
    pub fn DispatchScrollEvents(&self) -> bool {
        let targets = self.document.TakePendingScrollEvents();
        if targets.is_empty() {
            return false;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.DispatchPendingScrollEvents");
        trace.set("targets", targets.len() as f64);
        let document = self.document.Handle();
        let _ = self.WithHostRuntime(&mut |runtime| {
            // Each scroll event's listeners run in this Window's ScriptState.
            self.interaction.WithScriptRuntime(runtime, |engine| {
                for &target in &targets {
                    let (exists, is_document) = {
                        let owner = self.document.borrow();
                        let tree = owner.GetDocument();
                        (
                            tree.FindNodeById(target).is_some(),
                            tree.Node(tree.Root()).Id() == target,
                        )
                    };
                    if !exists {
                        continue;
                    }
                    engine.DispatchNativeDOMEvent(ScrollEvent(engine, is_document), target, &document);
                }
            });
        });
        self.PerformMicrotaskCheckpoint();
        true
    }

    /// Step 11 of PageAnimator::ServiceScriptedAnimations (page_animator.cc:
    /// 289-320): after the document's animations updated, ScriptedAnimation
    /// Controller::DispatchEvents runs every queued Document::
    /// EnqueueAnimationFrameEvent event that is not a scroll, resize,
    /// pagereveal or MediaQueryListEvent: the CSS transition and animation
    /// events (css_animations.cc:3493-3517, 3688-3702) and the dialog close
    /// event (html_dialog_element.cc:454-458), in enqueue order, in this
    /// Window's realm, then the checkpoint. Returns whether any was queued.
    pub fn DispatchAnimationFrameEvents(&self) -> bool {
        let frame_events = self.document.borrow().GetDocument().TakePendingAnimationFrameEvents();
        if frame_events.is_empty() {
            return false;
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.DispatchAnimationFrameEvents");
        trace.set("animation_frame_events", frame_events.len() as f64);
        let document = self.document.Handle();
        let _ = self.WithHostRuntime(&mut |runtime| {
            self.interaction.WithScriptRuntime(runtime, |engine| {
                for record in &frame_events {
                    let exists = {
                        let owner = self.document.borrow();
                        owner.GetDocument().FindNodeById(record.node_id).is_some()
                    };
                    if !exists {
                        continue;
                    }
                    let clock = engine.Query().EventClock();
                    let event = AnimationFrameEventFor(record, clock.as_ref());
                    engine.DispatchNativeDOMEvent(event, record.node_id, &document);
                }
            });
        });
        self.PerformMicrotaskCheckpoint();
        true
    }

    /// One interaction turn of this Window's frame (an InteractionEngine
    /// turn: input, hover recompute, a frame task) opened from outside
    /// script: this Window's realm is entered once and its ScriptState lent
    /// to `turn` as the turn's script (`TurnScope::script`), then the
    /// task-end checkpoint runs.
    pub fn RunInteractionTurn<R>(
        &self,
        turn: impl FnOnce(&dyn interaction::script::ScriptInvocation) -> R,
    ) -> io::Result<R> {
        self.ScheduleCustomElementBackupReactions();
        let mut turn = Some(turn);
        let mut result = None;
        let bindings = self.web_api.DOMBindings().clone();
        let invocation = self.WithHostRuntime(&mut |runtime| {
            webapi::dom_bindings::DOMJavaScriptBindings::RunNavigationInvocation(
                &bindings,
                runtime,
                &mut |script| {
                    let turn = turn.take().expect("one interaction turn");
                    result = Some(turn(script));
                },
            );
        });
        self.PerformMicrotaskCheckpoint();
        invocation?;
        result.ok_or_else(|| io::Error::other("interaction turn did not run"))
    }
    /// A frame closure task (form restore, form or anchor navigation) run in
    /// this Window's invocation with its listeners in scope; the form
    /// submissions it prepared complete before the task ends.
    pub fn RunInteractionClosureTask(&self, task: impl FnOnce()) -> io::Result<()> {
        self.ScheduleCustomElementBackupReactions();
        let mut task = Some(task);
        let interaction = self.interaction.clone();
        let invocation = self.WithHostRuntime(&mut |runtime| {
            // The turn completes the form submissions the task prepared.
            interaction.WithScriptRuntime(runtime, |_| {
                if let Some(task) = task.take() {
                    task();
                }
            });
        });
        self.PerformMicrotaskCheckpoint();
        invocation
    }

    /// A DOM mutation the embedder applies to this Window's Document as its
    /// own script turn (DevTools DOM edits): popover and dialog methods run
    /// their popup lifecycle, any other mutation goes through the frame with
    /// this invocation lent to a removal's focus step.
    pub fn ApplyDOMMutation(&self, mutation: &dom::dom_mutation::DOMMutation) -> io::Result<()> {
        let frame = self
            .Frame()
            .ok_or_else(|| io::Error::other("Window has no frame"))?;
        let mut result = Ok(());
        self.WithHostRuntime(&mut |runtime| {
            result = (|| {
                if !self
                    .interaction
                    .ApplyPopupMutation(mutation, runtime)
                    .map_err(|error| io::Error::other(error.to_string()))?
                {
                    let mut turn = HostRuntimeFocusTurn {
                        interaction: &*self.interaction,
                        runtime: &mut *runtime,
                    };
                    frame
                        .ApplyDOMMutation(mutation, Some(&mut turn))
                        .unwrap_or_else(|error| std::panic::panic_any(error));
                }
                self.interaction
                    .DrainPopupLifecycle(runtime)
                    .map_err(|error| io::Error::other(error.to_string()))
            })();
        })?;
        result?;
        self.FinishInputTask();
        Ok(())
    }

    /// The end of an input task that ran outside a script turn:
    /// custom-element backup reactions, then the tasks the input queued.
    pub fn FinishInputTask(&self) {
        self.ScheduleCustomElementBackupReactions();
        self.FlushTasks();
    }

    /// Connect script-inserted `<script>` preparation to this Window
    /// (ScriptLoader::PrepareScript for connected scripts; the prepared
    /// tasks post to this Window's task queue).
    pub fn InstallDynamicScriptHooks(&self, dynamic: &Rc<DynamicScriptTasks>) {
        let prepare = Rc::downgrade(dynamic);
        self.connected
            .SetScriptPreparer(Some(Rc::new(move |document, node| {
                if let Some(dynamic) = prepare.upgrade() {
                    dynamic.PrepareConnectedScript(document, node, true)?;
                }
                Ok(())
            })));
        *self.dynamic.borrow_mut() = Some(dynamic.clone());
        let window = self.self_.clone();
        self.web_api.SetTaskRegistrationFlusher(Rc::new(move || {
            let _trace = browser_tracing::span("task", "Page.FlushTaskRegistrations");
            if let Some(window) = window.upgrade() {
                window.FlushTasks();
            }
        }));
    }

    /// The Window load completion of this Window's Document, run from the
    /// Loader's `ScriptHost::DispatchLoadEvent` (Document::ImplicitClose,
    /// `DispatchWindowLoadEvent`), with this Window's microtask checkpoint
    /// after each event, then the dynamic-script task flush. The owner
    /// element's load event in the parent follows from the frame's
    /// DispatchDidFinishLoad (`DispatchOwnerLoadEvent` on the parent Window).
    pub fn DispatchLoadEvent(&self, scheduler: &mut ScriptScheduler, executor: &dyn ScriptExecutor) {
        self.DispatchDocumentLoad(Some(scheduler), executor);
    }

    pub fn DispatchInitialDocumentLoadEvent(&self) -> bool {
        self.DispatchDocumentLoad(None, &*self.executor)
    }

    fn DispatchDocumentLoad(
        &self,
        mut scheduler: Option<&mut ScriptScheduler>,
        executor: &dyn ScriptExecutor,
    ) -> bool {
        let client = self.ScriptLoadClient();
        let dispatched =
            DispatchWindowLoadEvent(&self.document, &self.web_api, &mut |event: LifecycleEventType| {
                executor.WithRuntimeAndRealm(&mut |runtime, realm| {
                    let mut client = client.borrow_mut();
                    if let Some(scheduler) = scheduler.as_deref_mut() {
                        scheduler.DispatchLifecycleEvent(event, runtime, realm, &mut *client);
                    } else {
                        ScriptScheduler::DispatchLifecycleListeners(
                            &self.document.Handle(), self.web_api.DOMBindings(),
                            event, runtime, realm, &mut *client, None,
                        );
                        client.DidDispatchLifecycleEvent(event.EventTypeName());
                    }
                });
                self.PerformMicrotaskCheckpoint();
            });
        if dispatched {
            if self.IsCurrent() {
                browser_tracing::timeline::mark("MarkLoad");
            }
            self.FlushTasks();
        }
        dispatched
    }

    /// HTMLFrameOwnerElement::DispatchLoad (html_frame_owner_element.cc) on
    /// this, the parent's, Window: the owner element `owner` of a child
    /// frame whose load finished receives its load event in a task of this
    /// Window, while `delay` keeps this Document's load event waiting.
    pub fn DispatchOwnerLoadEvent(
        &self,
        owner: u64,
        delay: Option<dom::load_event_delay_count::LoadEventDelayLease>,
    ) {
        let window = self.self_.clone();
        self.web_api.WindowBindings().borrow_mut().EnqueueTaskWithRuntime(
            Box::new(move |runtime, realm| {
                let _delay = delay;
                let Some(window) = window.upgrade() else {
                    return;
                };
                let present = window
                    .document
                    .borrow()
                    .GetDocument()
                    .FindNodeById(owner)
                    .is_some();
                if !present {
                    return;
                }
                let document = window.document.Handle();
                let interaction = window.interaction.clone();
                runtime
                    .WithHostRuntime(realm, &mut |runtime| {
                        interaction.WithScriptRuntime(runtime, |engine| {
                            engine.DispatchNativeDOMEvent(
                                LoadOrErrorEvent(engine, true),
                                owner,
                                &document,
                            );
                        });
                    })
                    .unwrap_or_else(|error| std::panic::panic_any(error));
            }),
            None,
        );
    }

    /// LocalDOMWindow::Reset -> FrameDestroyed (local_dom_window.cc
    /// 1119-1168): the Window stops being its frame's Window; it drops its
    /// execution-context state and lets go of its Document.
    pub fn Retire(&self) {
        if self.retired.replace(true) {
            return;
        }
        RetireWindow(&self.web_api);
    }
}

impl loader::LoaderScriptExecutor for LocalDOMWindow {
    fn IsCurrent(&self) -> bool {
        LocalDOMWindow::IsCurrent(self)
    }

    fn SetModuleCompilationWake(&self, wake: Option<loader::network::URLWakeCallback>) {
        self.executor.SetModuleCompilationWake(wake);
    }
}

impl crate::document_pipeline::ScriptLoadingHost for LocalDOMWindow {
    fn ScriptLoadClient(&self) -> Rc<RefCell<dyn ScriptLoadClient>> {
        LocalDOMWindow::ScriptLoadClient(self)
    }
    fn Executor(&self) -> &dyn ScriptExecutor {
        &*self.executor
    }
    fn Bindings(&self) -> Rc<RefCell<webapi::dom_bindings::DOMJavaScriptBindings>> {
        self.web_api.DOMBindings().clone()
    }
    fn InstallDynamicScriptHooks(&self, dynamic: &Rc<DynamicScriptTasks>) {
        LocalDOMWindow::InstallDynamicScriptHooks(self, dynamic);
    }
    fn DispatchLoadEvent(&self, scheduler: &mut ScriptScheduler) {
        LocalDOMWindow::DispatchLoadEvent(self, scheduler, &*self.executor);
    }
}

// Source html_frame_owner_element.cc / html_script_element.cc callers:
// DispatchEvent(*Event::Create(kLoad or kError)), a plain Event that neither
// bubbles nor cancels.
pub(crate) fn LoadOrErrorEvent(
    engine: &interaction::Interaction<'_>,
    load: bool,
) -> interaction::events::EventRef {
    use interaction::events::{Event, EventRef};
    let clock = engine.Query().EventClock();
    EventRef::new(Event::CreateWithType(
        if load { "load" } else { "error" },
        clock.as_ref(),
    ))
}

// Document::EnqueueScrollEventForNode (document.cc): the Document's scroll
// event bubbles (to the Window); an element's does not.
fn ScrollEvent(
    engine: &interaction::Interaction<'_>,
    is_document: bool,
) -> interaction::events::EventRef {
    use interaction::events::{Event, EventRef};
    let clock = engine.Query().EventClock();
    EventRef::new(if is_document {
        Event::CreateBubble("scroll", clock.as_ref())
    } else {
        Event::CreateWithType("scroll", clock.as_ref())
    })
}

/// The Event a Document::EnqueueAnimationFrameEvent record names: a plain
/// Event (the dialog close event), or the TransitionEvent / AnimationEvent
/// CSSAnimations' event delegates create (css_animations.cc:3501-3502,
/// 3698-3699).
fn AnimationFrameEventFor(
    record: &dom::persistent_document::AnimationFrameEvent,
    clock: &dyn interaction::events::EventClock,
) -> interaction::events::EventRef {
    use dom::persistent_document::AnimationFrameEventDetail as Detail;
    use interaction::events::{AnimationEvent, Event, EventRef, TransitionEvent};
    match &record.detail {
        Detail::Event => EventRef::new(Event::CreateWithType(record.event_type, clock)),
        Detail::BubblingEvent => EventRef::new(Event::CreateBubble(record.event_type, clock)),
        Detail::Transition {
            property_name,
            elapsed_time,
            pseudo_element,
        } => EventRef::new(TransitionEvent::Create(
            record.event_type,
            property_name.clone(),
            *elapsed_time,
            pseudo_element.clone(),
            clock,
        )),
        Detail::Animation {
            animation_name,
            elapsed_time,
            pseudo_element,
        } => EventRef::new(AnimationEvent::Create(
            record.event_type,
            animation_name.clone(),
            *elapsed_time,
            pseudo_element.clone(),
            clock,
        )),
    }
}

/// A popup lifecycle failure as the DOM mutation ABI reports it
/// (HTMLElement::ShowPopoverInternal / HTMLDialogElement::showModal throw
/// InvalidStateError).
pub(crate) fn PopupMutationError(
    error: interaction::embedder::popup::PointerDomError,
) -> dom::error::DOMException {
    eprintln!("rechrom-popup-error\t{error}");
    dom::error::DOMException {
        kind: dom::error::DOMExceptionKind::InvalidStateError,
        message: "popup lifecycle mutation failed",
    }
}

/// The Agent-scoped services every new Window's WebAPI engine shares: the
/// XMLHttpRequest transport identity and the user agent. Requests and tasks
/// stay owned by the Window that created them; a new Window never takes the
/// old Window's jobs.
#[derive(Clone)]
pub struct WindowScriptFactory {
    features: webapi::WebApiFeatures,
    xhr: Rc<RefCell<Box<dyn XMLHttpRequestTransport>>>,
    user_agent: String,
    navigator_platform: Rc<str>,
    execution_context: webapi::ExecutionContextPreferences,
    /// The embedder's User-Agent Client Hints metadata, which every
    /// Window's NavigatorUA::userAgentData reads (Platform::UserAgent
    /// Metadata, navigator_ua.cc:14-38).
    user_agent_metadata: Rc<weborigin::user_agent_metadata::UserAgentMetadata>,
    /// The Page's worker thread service every new Window's dedicated
    /// workers start their threads through (None: no workers).
    workers: Option<std::sync::Arc<dyn webapi::WorkerThreadHost>>,
    /// The Page's document thread wake, shared by every Window this factory
    /// creates (each reads it when a request starts, so a Window created
    /// before the host supplied it uses it too).
    document_wake: webapi::DocumentThreadWake,
}

impl WindowScriptFactory {
    pub fn new(
        xhr: Box<dyn XMLHttpRequestTransport>,
        user_agent: String,
        user_agent_metadata: weborigin::user_agent_metadata::UserAgentMetadata,
        navigator_platform: String,
        execution_context: webapi::ExecutionContextPreferences,
    ) -> Self {
        Self {
            features: Default::default(),
            xhr: Rc::new(RefCell::new(xhr)),
            user_agent,
            user_agent_metadata: Rc::new(user_agent_metadata),
            navigator_platform: navigator_platform.into(),
            execution_context,
            workers: None,
            document_wake: Rc::default(),
        }
    }

    /// The host's document thread wake (the Page's loading wake): every
    /// Window's XMLHttpRequest and fetch() completions post their
    /// networking task and call it.
    pub fn SetDocumentThreadWake(&self, wake: loader::network::URLWakeCallback) {
        *self.document_wake.borrow_mut() = Some(wake);
    }

    pub fn WebApiFeatures(&self) -> &webapi::WebApiFeatures {
        &self.features
    }

    pub fn WithWebApi(mut self, features: webapi::WebApiFeatures) -> Self {
        self.features = features;
        self
    }

    /// The Page's worker thread service for the Windows this factory
    /// creates (core/workers' WorkerThread placement belongs to the
    /// embedding).
    pub fn WithWorkerThreadHost(
        mut self,
        workers: Option<std::sync::Arc<dyn webapi::WorkerThreadHost>>,
    ) -> Self {
        self.workers = workers;
        self
    }

    /// LocalDOMWindow::Create for `document`: a new Window's WebAPI engine
    /// over the frame's DOM host, its effect route and its performance
    /// timeline.
    pub fn CreateWindow(
        &self,
        document: &Rc<dyn IDocumentEngine>,
        host: DOMBindingsHost,
        effects: Rc<dyn Fn(WebApiEffect)>,
        timing: Rc<WindowPerformanceTiming>,
    ) -> WebApiEngine {
        let mut host = host;
        host.web_api = self.features.clone();
        let web_api = WebApiEngine::WithPerformanceTiming(
            document.Handle(),
            host,
            Box::new(SharedXMLHttpRequestTransport(self.xhr.clone())),
            self.user_agent.clone(),
            effects,
            timing,
        );
        web_api.ApplyMutation(WebApiMutation::SetExecutionContextPreferences(self.execution_context));
        web_api.ApplyMutation(WebApiMutation::SetUserAgentMetadata(
            self.user_agent_metadata.clone(),
            self.navigator_platform.clone(),
        ));
        if let Some(workers) = &self.workers {
            web_api.BindWorkerThreadHost(workers.clone());
        }
        web_api.BindDocumentThreadWake(self.document_wake.clone());
        web_api
    }

    /// The reused initial empty Window's WebAPI engine for the committed
    /// `document` (DocumentLoader::InitializeWindow's reuse branch): the same
    /// Window services as `previous`, fresh Document bindings.
    pub fn CreateWindowForReuse(
        &self,
        document: &Rc<dyn IDocumentEngine>,
        host: DOMBindingsHost,
        previous: &WebApiEngine,
        effects: Rc<dyn Fn(WebApiEffect)>,
    ) -> WebApiEngine {
        WebApiEngine::ForWindowReuse(document.Handle(), host, previous, effects)
    }
}

/// The media and environment facts a new Window starts with (LocalFrame's
/// viewport, device scale and the Page's preferences).
#[derive(Clone, Copy)]
pub struct WindowEnvironment {
    pub screen_info: Option<display_values::ScreenInfo>,
    pub width: f64,
    pub height: f64,
    /// LocalFrame::DevicePixelRatio: the inspector override (host DSF /
    /// layout zoom) multiplied by LayoutZoomFactor.
    pub scale: f64,
    pub preferred_color_scheme: Option<style::PreferredColorScheme>,
    pub forced_colors: Option<style::media_queries::forced_colors::ForcedColors>,
    pub prefers_reduced_motion: Option<bool>,
    /// The Page's pointer-device Settings (pointer and hover media
    /// features, NavigatorEvents::maxTouchPoints).
    pub pointer_device: Option<style::media_queries::web_preferences::PointerDeviceSettings>,
}

/// Apply the frame's environment to a new Window.
pub(crate) fn ApplyWindowEnvironment(web_api: &WebApiEngine, environment: WindowEnvironment) {
    web_api.ApplyMutation(WebApiMutation::SetViewport {
        width: environment.width,
        height: environment.height,
        scale: environment.scale,
    });
    if let Some(screen) = environment.screen_info {
        web_api.ApplyMutation(WebApiMutation::SetScreenInfo(screen));
    }
    if let Some(reduced) = environment.prefers_reduced_motion {
        web_api.ApplyMutation(WebApiMutation::SetPrefersReducedMotion(reduced));
    }
    if let Some(scheme) = environment.preferred_color_scheme {
        web_api.ApplyMutation(WebApiMutation::SetPreferredColorScheme(scheme));
    }
    if let Some(forced) = environment.forced_colors {
        web_api.ApplyMutation(WebApiMutation::SetForcedColors(forced));
    }
    if let Some(settings) = environment.pointer_device {
        web_api.ApplyMutation(WebApiMutation::SetPointerDeviceSettings(settings));
    }
}

/// LocalDOMWindow's URL: the Document's URL.
pub(crate) fn ApplyDocumentURL(web_api: &WebApiEngine, document: &Rc<dyn IDocumentEngine>) {
    web_api.ApplyMutation(WebApiMutation::SetURL(
        document.borrow().GetDocument().DocumentURL().to_owned(),
    ));
}

/// LocalDOMWindow::Reset → FrameDestroyed (local_dom_window.cc): a Window
/// that is not reused drops its execution context state and lets go of its
/// Document.
fn RetireWindow(previous: &WebApiEngine) {
    previous.WindowBindings().borrow_mut().ResetForNewWindow();
    previous.DOMBindings().borrow_mut().DisassociateWindowDocument();
}

/// LocalWindowProxy::Initialize for a child frame's new Window
/// (ScriptController's child context): create the Window's realm as a child
/// of the Agent's main realm and install the bootstrap WebIDL
/// infrastructure in it. The first bootstrap exception fails the Window.
pub(crate) fn CreateChildWindowRealm(
    script: &mut ScriptEngine,
    web_api: &WebApiEngine,
) -> io::Result<JavaScriptRealm> {
    let parent = script.Realm().clone();
    let realm = script
        .RuntimeMut()
        .CreateChildRealm(&parent, web_api.RealmGlobalHost())
        .map_err(|error| io::Error::other(error.message))?;
    let bootstrap_errors = web_api
        .InstallWindowRealm(script.RuntimeMut(), &realm)
        .map_err(|error| io::Error::other(error.message))?;
    if let Some(error) = bootstrap_errors.into_iter().next() {
        return Err(io::Error::other(error.message));
    }
    Ok(realm)
}

/// `CreateChildWindowRealm` from inside a running host callback (a
/// WindowProxy access that creates the frame's Window lazily): the realm is
/// created and bootstrapped with the host runtime the caller holds.
pub(crate) fn CreateChildWindowRealmInHost(
    host: &mut dyn JavaScriptHostRuntime,
    web_api: &WebApiEngine,
) -> Result<JavaScriptRealm, JavaScriptException> {
    let realm = host.CreateChildRealm(web_api.RealmGlobalHost())?;
    let mut outcome = Ok(());
    host.WithRealm(&realm, &mut |host| {
        outcome = (|| {
            web_api.BindInitialHostObjectNamespaceInHost(host)?;
            web_api.BindRuntime(&realm);
            for source in web_api.BootstrapSources() {
                let result = host.EvaluateClassicScript(
                    &source.source.encode_utf16().collect::<Vec<_>>(),
                    &source.source_name,
                );
                if let Some(error) = result.exception {
                    return Err(error);
                }
            }
            Ok(())
        })();
    })?;
    outcome?;
    Ok(realm)
}

/// The Agent's ScriptController with the main frame's first Window: its
/// main realm over the Window's global, bootstrapped with the WebIDL
/// infrastructure. Returns the bootstrap exceptions in source order.
pub(crate) fn CreateMainScriptController(
    runtime: Box<dyn JavaScriptRuntime>,
    web_api: &WebApiEngine,
) -> (ScriptEngine, Vec<JavaScriptException>) {
    let mut script = ScriptEngine::new(runtime, web_api.WindowBindings().clone());
    let realm = script.Realm().clone();
    let started = browser_tracing::profile_input().then(std::time::Instant::now);
    let bootstrap_bytes = started.map(|_| {
        web_api.BootstrapSources().iter().map(|source| source.source.len()).sum::<usize>()
    }).unwrap_or_default();
    let bootstrap_errors = web_api
        .InstallWindowRealm(script.RuntimeMut(), &realm)
        .unwrap_or_else(|error| std::panic::panic_any(error));
    if let Some(start) = started {
        eprintln!(
            "javascript-realm-profile phase=bootstrap bytes={} ms={:.3}",
            bootstrap_bytes,
            start.elapsed().as_secs_f64() * 1000.
        );
    }
    (script, bootstrap_errors)
}

/// A frame Window's DOM binding mutation (its bindings' scoped mutation
/// emitter): apply the mutation to the Window's Document, then run the
/// insertion and attribute steps it requested on the Document's resource
/// clients (render-blocking processing, ImageLoader updates and connected
/// subtree discovery, as HTMLImageElement / Node::InsertedInto do).
pub fn ApplyWindowDOMMutation(
    document: &Rc<dyn IDocumentEngine>,
    discovery: &document_resources::ConnectedResourceDiscovery,
    resources: &document_resources::DocumentResourceFetcher,
    mutation: &dom::dom_mutation::DOMMutation,
) -> Result<(), dom::error::DOMException> {
    use dom::document_mutation::ResourceRequest;
    let effects = document.ApplyDOMMutation(mutation)?;
    discovery.ProcessRenderBlockingMutations();
    dom::attribute_lifecycle::DrainAttributeLifecycle(&document.Handle());
    for request in effects.resource {
        match request {
            ResourceRequest::LoadDeferredImage { node_id } => {
                resources.LoadDeferredHTMLImage(node_id);
            }
            ResourceRequest::ResetImage { node_id }
            | ResourceRequest::ImageReferrerPolicyChanged { node_id, .. } => {
                if let Some(node) = document.borrow().GetDocument().FindNodeById(node_id) {
                    resources
                        .UpdateHTMLImageLoader(
                            node,
                            dom::persistent_document::ImageLoaderUpdate::IgnorePreviousError,
                            false,
                        )
                        .unwrap_or_else(|error| std::panic::panic_any(error));
                }
            }
            ResourceRequest::DiscoverConnectedSubtree(request) => {
                let node = document.borrow().GetDocument().FindNodeById(request.root_node_id);
                if let Some(node) = node {
                    discovery
                        .PrepareSubtree(node, request.prepare_scripts)
                        .unwrap_or_else(|error| std::panic::panic_any(error));
                }
            }
        }
    }
    Ok(())
}

/// The Window load completion of any frame's Document, run from the
/// Loader's `ScriptHost::DispatchLoadEvent` (Document::ImplicitClose).
///
/// Document::CheckCompletedInternal (document.cc 4439-4445):
/// SetReadyState(kComplete) fires readystatechange, then, while the load
/// event is still needed, Document::DispatchLoadEventAndFinalize
/// (document.cc 4316-4363) marks kLoadEventInProgress, fires the Window load
/// event (LocalDOMWindow::DispatchLoadAndPageshowEvents ->
/// DispatchLoadEvent, which dispatches to the Window with the Document as
/// legacy target and no node event path) and marks kLoadEventCompleted. A
/// Document whose load event already completed runs none of it; the result
/// is whether the load event ran.
///
/// `dispatch` fires one lifecycle event in the frame's realm and performs
/// the microtask checkpoint that ends that event's script. The owner
/// element's load event in the parent (FrameOwner::DispatchLoad) and
/// LocalFrameClient::DispatchDidFinishLoad stay with each frame's client.
pub fn DispatchWindowLoadEvent(
    document: &Rc<dyn IDocumentEngine>,
    window: &WebApiEngine,
    dispatch: &mut dyn FnMut(LifecycleEventType),
) -> bool {
    use dom::document_parser_lifecycle::DocumentLoadEventProgress;
    if document.borrow().GetDocument().LoadEventFinished() {
        return false;
    }
    // Document::SetReadyState returns early for an unchanged state
    // (document.cc:1879–1884), including an initial Window's second load.
    if document.borrow().GetDocument().ReadyState()
        != dom::document_parser_lifecycle::DocumentReadyState::Complete
    {
        window.ApplyMutation(WebApiMutation::SetDocumentReadyState("complete".into()));
        dispatch(LifecycleEventType::kReadyStateChange);
    }
    document
        .borrow()
        .GetDocument()
        .SetLoadEventProgress(DocumentLoadEventProgress::InProgress);
    dispatch(LifecycleEventType::kLoad);
    document
        .borrow()
        .GetDocument()
        .SetLoadEventProgress(DocumentLoadEventProgress::Completed);
    true
}
