//! Script evaluation and the Page's task turns. Every frame's Window takes
//! its own task turn, scroll events and deadline (EventLoop task selection
//! over the Agent's Windows, in frame tree order); the main frame's Window
//! evaluates the embedder's scripts (ScriptController::
//! ExecuteScriptInMainWorld).
use super::*;
use event_loop::{OwnerTask, TaskSource};
use script_runner::local_dom_window::EvaluationMode;

/// Script evaluation and task turns.
impl Page {
    pub(super) fn NativeScripts(&self) -> io::Result<Rc<webapi::native::Scripts>> {
        let frame = self.MainFrame();
        let main = self.MainDocument();
        if let Some(scripts) = main.native_scripts.borrow().clone() {
            return Ok(scripts);
        }
        let document = main.engines.document.Handle();
        let bindings = frame.EnsureDomWindow(&main)?.map(|window| {
            window.interaction.BindingsForDocument(&document)
                .ok_or_else(|| io::Error::other("detached Window"))
        }).transpose()?;
        let registry = frame.GetEventHandlerRegistry()
            .ok_or_else(|| io::Error::other("detached frame"))?;
        let interaction = main.EventFrame()
            .ok_or_else(|| io::Error::other("detached Document"))?;
        let scripts = webapi::native::Scripts::new(&document, bindings.as_ref(), registry, interaction);
        main.native_scripts.replace(Some(scripts.clone()));
        Ok(scripts)
    }

    pub(super) fn RunReadyNativeScripts(&self) -> io::Result<()> {
        let scripts = self.state.MainFrame().CurrentDocument()
            .and_then(|main| main.native_scripts.borrow().clone());
        if let Some(scripts) = scripts {
            scripts.run_ready()?;
        }
        Ok(())
    }

    pub fn Evaluate(&mut self, source: &str, source_name: &str) -> io::Result<JavaScriptResult> {
        self.EvaluateWithDisposition(source, source_name, EvaluationMode::Script)
    }
    /// Execute an Inspector Runtime.evaluate task. Its direct exception is the
    /// protocol result, not an uncaught page-script error; asynchronous
    /// exceptions created by its microtask checkpoint remain page errors.
    #[cfg(feature = "inspector")]
    pub fn EvaluateForInspector(
        &mut self,
        source: &str,
        source_name: &str,
        await_promise: bool,
    ) -> io::Result<JavaScriptResult> {
        self.EvaluateWithDisposition(source, source_name, EvaluationMode::Inspector { await_promise })
    }
    /// Convert the completion in its owning realm without coercing objects or
    /// executing author getters. The returned handle stays on the Page thread.
    pub fn InspectorValue(
        &self,
        value: javascript::javascript_runtime::JavaScriptValue,
    ) -> io::Result<javascript::javascript_runtime::HostValue> {
        use javascript::javascript_runtime::HostValue;
        let window = self.MainWindow().ok_or_else(|| io::Error::other("Detached Window"))?;
        let value = HostValue::JavaScriptValue(value);
        let mut result = HostValue::default();
        window.WithHostRuntime(&mut |host| result = host.HostArgument(&value))?;
        Ok(result)
    }
    pub(super) fn EvaluateWithDisposition(
        &mut self,
        source: &str,
        source_name: &str,
        mode: EvaluationMode,
    ) -> io::Result<JavaScriptResult> {
        // An evaluation is one task: its script and microtask checkpoint
        // (V8 Runtime.evaluate, ClassicScript::RunScript). Loader work
        // (resource completions, the load event in Document::ImplicitClose)
        // runs in its own tasks, never inside an embedder evaluation.
        // Kept for the inspector only: a DevTools-driven readiness loop can
        // see "loading" forever while a completed resource waits for an
        // unrelated wake.
        if !matches!(mode, EvaluationMode::Script) {
            self.PumpLoading()?;
        }
        // ScriptController::ExecuteScriptInMainWorld reaches the main
        // world's WindowProxy, which initializes the Window's context if no
        // script ran in it yet (WindowProxy::InitializeIfNeeded): the main
        // frame's initial empty Document has no Window until then.
        let main = self.MainFrame();
        let window = match main.CurrentDocument() {
            Some(doc) => main.EnsureDomWindow(&doc)?,
            None => None,
        };
        let Some(window) = window else {
            return Ok(JavaScriptResult::Failure(
                javascript::javascript_runtime::JavaScriptExceptionKind::kRuntimeError,
                "No JavaScript runtime",
                "",
                0,
                0,
            ));
        };
        // An inspector evaluation reports its own direct exception.
        let result = window.Evaluate(source, source_name, mode)?;
        self.RunReadyNativeScripts()?;
        self.Lifecycle()
            .UpdateFrameAndStartVisibleDeferredImages()?;
        Ok(result)
    }
    /// Page.addScriptToEvaluateOnNewDocument's runImmediately
    /// (InspectorPageAgent::addScriptToEvaluateOnNewDocument →
    /// EvaluateScriptOnNewDocument for each of inspected_frames_): `source`
    /// runs now in every frame's main world, in frame tree order. The main
    /// frame's Window is created if no script ran yet (as Runtime.evaluate's
    /// ExecuteScriptInMainWorld does); a child frame without a Window has no
    /// context to run in. Exceptions are reported by the frame, not returned.
    pub fn EvaluateInAllFramesForInspector(&mut self, source: &str) -> io::Result<()> {
        let main = self.MainFrame();
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let window = if Rc::ptr_eq(&frame, &main) {
                frame.EnsureDomWindow(&doc)?
            } else {
                doc.Window()
            };
            let Some(window) = window else {
                continue;
            };
            if let Err(error) = window.EvaluateScriptOnNewDocument(
                source,
                "devtools:Page.addScriptToEvaluateOnNewDocument",
            ) {
                eprintln!("devtools: addScriptToEvaluateOnNewDocument runImmediately: {error}");
            }
        }
        self.Lifecycle()
            .UpdateFrameAndStartVisibleDeferredImages()?;
        Ok(())
    }
    /// The event loop admits each source independently, at most once
    /// while its task is outstanding. Only this Page touches either heap.
    pub fn TaskSources<C: From<OwnerTask<Page>>>() -> [TaskSource<Page, C>; 2] {
        [
            TaskSource::foreground(Self::LayoutGarbageCollectionRequested, || {
                C::from(Box::new(|page: &mut Page| {
                    page.CollectLayoutGarbage();
                    Ok(())
                }))
            }),
            TaskSource::background(Self::JavaScriptGarbageCollectionRequested, || {
                C::from(Box::new(|page: &mut Page| {
                    page.CollectJavaScriptGarbage();
                    Ok(())
                }))
            }),
        ]
    }

    /// WillProcessTask (blink_initializer.cc:104-110) covers ordinary,
    /// input and rendering tasks on this document sequence.
    pub fn BeginDocumentTask(&self) -> (browser_tracing::timeline::FrameScope, browser_tracing::Span) {
        animation::NotifyAnimationTaskStart();
        (self.TraceFrameScope(), browser_tracing::timeline::task())
    }

    /// Consume each dispatch once and retain the widget buffer across turns.
    /// The embedder posts only presentation request IDs to the impl queue.
    pub fn FinishDocumentTask(&mut self) -> Vec<u64> {
        if browser_tracing::enabled() {
            for event in &self.begin_frame.dispatched {
                let _scope = browser_tracing::scope(browser_tracing::Context {
                    input_id: browser_tracing::instant_id(event.queued_at),
                    ..Default::default()
                });
                let (kind, compositor_owned, compositor_nonblocking) = match &event.input {
                    interaction::input_events::InputEvent::Wheel(wheel) => {
                        (1.0, wheel.compositor_owned as u8 as f64, wheel.compositor_nonblocking as u8 as f64)
                    }
                    _ => (0.0, 0.0, 0.0),
                };
                let args = [
                    ("samples", event.samples as f64),
                    ("frame_aligned", 1.0),
                    ("kind", kind),
                    ("compositor_owned", compositor_owned),
                    ("compositor_nonblocking", compositor_nonblocking),
                ];
                browser_tracing::interval("input", "InputQueue", event.queued_at, event.dispatch_started, &args);
                browser_tracing::interval("input", "InputDispatch", event.dispatch_started, event.dispatch_finished, &args);
            }
        }
        self.begin_frame.dispatched.clear();
        self.TakeEventTimingPresentationRequests()
    }

    /// Execute one complete Page task turn, including its microtask checkpoint
    /// and any lifecycle update caused by that task. Task selection and wake
    /// delivery remain the responsibility of the embedding event loop.
    pub fn RunTask(&mut self) -> io::Result<()> {
        self.RunTaskTurn(0.0)
    }

    /// Drive Page tasks for a bounded interval. This is an explicit embedding
    /// helper for synchronous document bootstrap and tests; native operation
    /// uses `RunTask`, one event-loop turn at a time.
    pub fn RunFor(&mut self, budget: std::time::Duration) -> io::Result<()> {
        self.RunTaskTurn(budget.as_secs_f64() * 1000.0)
    }

    pub(super) fn RunTaskTurn(&mut self, milliseconds: f64) -> io::Result<()> {
        let mut trace = browser_tracing::span("lifecycle", "Page.RunTask");
        trace.set("budget_ms", milliseconds);
        let main_loader = self.state.MainFrameLoader().clone();
        trace.set("loading", main_loader.IsLoading() as u8 as f64);
        let prologue_trace = browser_tracing::span("lifecycle", "Page.TaskTurnPrologue");
        if self.state.LinkHighlightDeadline().is_some_and(|end| end <= std::time::Instant::now()) {
            self.state.SetTapHighlight(None);
        }
        {
            // IntersectionObserverController::DeliverNotifications posted on
            // kInternalIntersectionObserver: the root Window's callbacks run
            // in its invocation.
            let domain = self.state.FrameTree().clone();
            match self.MainFrame().DomWindow() {
                Some(window) => window.RunIntersectionTask(&mut || domain.RunIntersectionTask()),
                None => domain.RunIntersectionTask(),
            }
        }
        let flush = self.begin_frame.source.is_none();
        if let Some(mut handler) = self.Lifecycle().OptionalInput() {
            handler.Service(input::ScheduledInput::Task { flush })?;
        }
        main_loader.BeginTaskTurn(milliseconds);
        drop(prologue_trace);
        let result = (|| {
            // The main frame's task turn (each child frame's runs in
            // FrameTree::RunChildLoaderTaskTurns).
            if let Some(main) = self.state.MainFrame().CurrentDocument() {
                main.engines.document
                    .borrow()
                    .GetDocument()
                    .FireDueRenderBlockingTimers(std::time::Instant::now());
            }
            let started = browser_tracing::profile_input().then(std::time::Instant::now);
            let was_loading = main_loader.IsLoading();
            self.PumpLoading()?;
            // A clean frame does not imply that late image/font requests have no
            // work. Continue their transport/completion lifecycle after window load.
            let pending_resources = self
                .state
                .MainFrame()
                .CurrentDocument()
                .is_some_and(|main| main.HasPendingResources());
            if !was_loading && pending_resources {
                // Resource completion is an ordinary Page task. Keep the
                // same one-completion admission used while the document is
                // loading; a late image/font must not turn one wake into an
                // unbounded decode batch.
                self.Lifecycle().ResolveStylesAndLoadResources(1)?;
            }
            let housekeeping_trace =
                browser_tracing::span("lifecycle", "Page.TaskTurnHousekeeping");
            self.Lifecycle().ProcessFontLoadingEffects();
            let loading_done = started.map(|start| start.elapsed());
            let scheduler = self.Scheduler();
            let ran_popup_task = scheduler.RunDuePopupTask(std::time::Instant::now())?;
            drop(housekeeping_trace);
            // A javascript: URL may synchronously replace the main Document
            // after PumpLoading. Retire the old presentation even on error.
            let generation = self.state.MainFrame().generation.get();
            let result = scheduler.RunWindowTasks(
                milliseconds,
                ran_popup_task,
                self.begin_frame.source.is_none(),
            );
            if self.state.MainFrame().generation.get() != generation {
                self.DidInstallNewDocument();
            }
            result?;
            self.RunReadyNativeScripts()?;
            let tasks_done = started.map(|start| start.elapsed());
            self.Lifecycle()
                .UpdateFrameAndStartVisibleDeferredImages()?;
            if let Some(start) = started {
                if start.elapsed() >= std::time::Duration::from_millis(16) {
                    eprintln!(
                        "page-task-profile loading_ms={:.3} script_tasks_ms={:.3} lifecycle_ms={:.3} total_ms={:.3}",
                        loading_done.unwrap().as_secs_f64() * 1000.0,
                        (tasks_done.unwrap() - loading_done.unwrap()).as_secs_f64() * 1000.0,
                        (start.elapsed() - tasks_done.unwrap()).as_secs_f64() * 1000.0,
                        start.elapsed().as_secs_f64() * 1000.0
                    );
                }
            }
            Ok(())
        })();
        // IO failures must not leave a one-turn allowance attached to later
        // Evaluate/Apply/Dispatch or the explicit synchronous parser adapter.
        main_loader.EndTaskTurn();
        {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateCursor");
            self.Lifecycle().UpdateCursor();
        }
        result
    }

    pub fn LayoutGarbageCollectionRequested(&self) -> bool {
        foundation::IsLayoutHeapCollectionRequested()
    }

    /// cppgc::Sweeper::IncrementalSweepTask uses a 5 ms foreground
    /// budget. Native pointers and finalizers stay on the heap's owner.
    pub fn CollectLayoutGarbage(&mut self) {
        foundation::CollectLayoutHeapIncrementally(std::time::Duration::from_millis(5));
    }

    /// Earliest ordinary Window task deadline. Document/resource, XMLHttpRequest
    /// and fetch() transports and dedicated workers wake the owner through
    /// `SetLoadingWakeCallback` (their posted tasks then report now); this
    /// value covers timers and tasks already runnable.
    pub fn NextTaskDeadline(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        self.Scheduler().NextTaskDeadline(now)
            .into_iter().chain(self.state.LinkHighlightDeadline()).min()
    }

    pub(super) fn Scheduler(&self) -> PageScheduler<'_> {
        PageScheduler {
            frames: self.state.FrameTree(),
            input: self.MainThreadEventQueue(),
            popup_tasks: &self.state.chrome_client.popup_tasks,
        }
    }
}

/// PageSchedulerImpl selects work from the frame schedulers. Each Window
/// and loader retains its own queue. A turn borrows them in frame-tree order.
pub(super) struct PageScheduler<'a> {
    pub(super) frames: &'a Rc<local_frame::FrameTree>,
    input: Option<interaction::input_events::WidgetInput<'a>>,
    pub(super) popup_tasks: &'a super::popup_tasks::PagePopupTasks,
}

impl PageScheduler<'_> {
    fn RunWindowTasks(
        &self,
        milliseconds: f64,
        ran_popup_task: bool,
        render_on_task: bool,
    ) -> io::Result<()> {
        let main_loader = self.frames.main_frame.Loader();
        // The main frame's loader-owned module script work runs first (a
        // module evaluation is one task). It no longer holds back the
        // main Window's own task sources: Blink's loading and module
        // tasks share the main thread's normal-priority queues with
        // networking, timers and DOM manipulation, and the scheduler
        // keeps selecting ready tasks from all of them
        // (MainThreadSchedulerImpl / SequenceManager), so a page that
        // keeps loading or evaluating modules never starves its Window
        // (its fetch() and XMLHttpRequest completions included).
        let main_window = self.frames.main_frame.DomWindow();
        let module_turn_open = match (&main_window, ran_popup_task) {
            (Some(window), false) => main_loader.RunScriptTaskTurn(milliseconds, Some(&**window))?,
            _ => false,
        };
        // Document::ExecuteJavaScriptUrls, the main frame's kNetworking
        // task (each child frame's runs in its loader task turn).
        let main_frame = &self.frames.main_frame;
        if main_frame.NeedsJavaScriptUrlTask() {
            main_frame.ExecuteJavaScriptUrls()?;
        }
        // One task turn of every frame's Window, in frame tree order.
        for frame in self.frames.FramesInTreeOrder() {
            let Some(window) = frame.DomWindow() else {
                continue;
            };
            if Rc::ptr_eq(&frame, main_frame) {
                // A due popup task was this turn's main-frame task
                // (RunDuePopupTask); the main Window's tasks follow in
                // the next turn.
                if ran_popup_task {
                    browser_tracing::instant(
                        "fetch",
                        "MainWindowTaskTurnDeferred",
                        &[("ran_popup_task", 1.0)],
                    );
                    continue;
                }
                if !module_turn_open {
                    // Module or loading work used the loader's task
                    // budget this turn; the Window's tasks still run.
                    browser_tracing::instant("fetch", "MainWindowTaskTurnAfterModuleWork", &[]);
                }
            }
            window.RunTaskTurn(milliseconds);
        }
        // Hosts without a BeginFrameSource treat this task turn as their
        // rendering opportunity. Native hosts dispatch the same queue in
        // Page::UpdateRendering before rAF.
        if render_on_task {
            for frame in self.frames.FramesInTreeOrder() {
                if let Some(window) = frame.DomWindow() {
                    window.DispatchScrollEvents();
                    window.DispatchAnimationFrameEvents();
                }
            }
        }
        {
            let _trace = browser_tracing::span("lifecycle", "Page.AdvanceNavigations");
            self.frames.RunChildLoaderTaskTurns(milliseconds)?;
        }
        Ok(())
    }

    fn NextTaskDeadline(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        let frames = self.frames.FramesInTreeOrder();
        let script_deadline = frames
            .iter()
            .filter_map(|frame| frame.DomWindow()?.NextTaskDeadline(now))
            .min();
        // The main frame's task turn fires its Document's render-blocking
        // timers (`RunTaskTurn`).
        let render_blocking_deadline = self.frames.main_frame.CurrentDocument().and_then(|doc| {
            doc.engines.document
                .borrow()
                .GetDocument()
                .NextRenderBlockingTimerDeadline()
        });
        // The document's installed editing engine owns the blink deadline.
        let caret_deadline = frames
            .iter()
            .filter_map(|frame| frame.CurrentDocument()?.Interaction()?.Query().NextCaretBlinkDeadline())
            .min();
        // Each frame's DocumentTimelineTiming timer (WakeAfter).
        let animation_deadline = frames
            .iter()
            .filter_map(|frame| {
                frame
                    .CurrentDocument()?
                    .engines.animation
                    .borrow()
                    .NextServiceDeadline()
            })
            .min();
        [
            script_deadline,
            animation_deadline,
            self.input
                .and_then(|input| input.NextGestureDeadlineDelay())
                .and_then(|delay| now.checked_add(delay)),
            render_blocking_deadline,
            caret_deadline,
            self.popup_tasks.NextDeadline(),
            self.frames.intersection_deadline.get(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}
