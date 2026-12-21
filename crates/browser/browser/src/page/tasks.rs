//! Script evaluation and the Page's task turns. Every frame's Window takes
//! its own task turn, scroll events and deadline (EventLoop task selection
//! over the Agent's Windows, in frame tree order); the main frame's Window
//! evaluates the embedder's scripts (ScriptController::
//! ExecuteScriptInMainWorld).
use super::*;

/// Script evaluation and task turns.
impl Page {
    pub fn Evaluate(&mut self, source: &str, source_name: &str) -> io::Result<JavaScriptResult> {
        self.EvaluateWithDisposition(source, source_name, false)
    }
    /// Execute an Inspector Runtime.evaluate task. Its direct exception is the
    /// protocol result, not an uncaught page-script error; asynchronous
    /// exceptions created by its microtask checkpoint remain page errors.
    pub fn EvaluateForInspector(
        &mut self,
        source: &str,
        source_name: &str,
    ) -> io::Result<JavaScriptResult> {
        self.EvaluateWithDisposition(source, source_name, true)
    }
    pub(super) fn EvaluateWithDisposition(
        &mut self,
        source: &str,
        source_name: &str,
        inspector: bool,
    ) -> io::Result<JavaScriptResult> {
        // An evaluation is one task: its script and microtask checkpoint
        // (V8 Runtime.evaluate, ClassicScript::RunScript). Loader work
        // (resource completions, the load event in Document::ImplicitClose)
        // runs in its own tasks, never inside an embedder evaluation.
        // Kept for the inspector only: a DevTools-driven readiness loop can
        // see "loading" forever while a completed resource waits for an
        // unrelated wake.
        if inspector {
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
        let result = window.Evaluate(source, source_name, !inspector)?;
        self.UpdateFrameAndStartVisibleDeferredImages()?;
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
        self.UpdateFrameAndStartVisibleDeferredImages()?;
        Ok(())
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
        // PerformanceMonitor::WillProcessTask's start time.
        let turn_start = std::time::Instant::now();
        let mut trace = browser_tracing::span("lifecycle", "Page.RunTask");
        trace.set("budget_ms", milliseconds);
        let main_loader = self.MainFrameLoader();
        trace.set("loading", main_loader.IsLoading() as u8 as f64);
        let prologue_trace = browser_tracing::span("lifecycle", "Page.TaskTurnPrologue");
        self.state.RunTextOverflowLayoutInvalidationTasks();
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
        self.RunGestureTimeouts()?;
        if self.begin_frame.source.is_none() {
            self.FlushFrameInputs()?;
        }
        main_loader.BeginTaskTurn(milliseconds);
        drop(prologue_trace);
        let result = (|| {
            // The main frame's task turn (each child frame's runs in
            // FrameTree::RunChildLoaderTaskTurns).
            if let Some(main) = self.state.MainFrame().CurrentDocument() {
                main.document
                    .borrow()
                    .GetDocument()
                    .FireDueRenderBlockingTimers(std::time::Instant::now());
            }
            let started = browser_tracing::profile_input()
                .then(std::time::Instant::now);
            let was_loading = main_loader.IsLoading();
            self.PumpLoading()?;
            // A clean frame does not imply that late image/font requests have no
            // work. Continue their transport/completion lifecycle after window load.
            let pending_resources = self
                .state
                .MainFrame()
                .CurrentDocument()
                .and_then(|main| main.Resources())
                .is_some_and(|resources| {
                resources.HasPendingStyleSheets()
                    || resources.HasPendingImages()
                    || resources.HasPendingFonts()
                    || resources.HasPendingRawResources()
            });
            if !was_loading && pending_resources {
                // Resource completion is an ordinary Page task. Keep the
                // same one-completion admission used while the document is
                // loading; a late image/font must not turn one wake into an
                // unbounded decode batch.
                self.ResolveStylesAndLoadResources(1)?;
            }
            let housekeeping_trace =
                browser_tracing::span("lifecycle", "Page.TaskTurnHousekeeping");
            self.ProcessFontLoadingEffects();
            let loading_done = started.map(|start| start.elapsed());
            let ran_popup_task = self.RunDuePopupTask(std::time::Instant::now())?;
            drop(housekeeping_trace);
            // The main frame's loader-owned module script work runs first (a
            // module evaluation is one task). It no longer holds back the
            // main Window's own task sources: Blink's loading and module
            // tasks share the main thread's normal-priority queues with
            // networking, timers and DOM manipulation, and the scheduler
            // keeps selecting ready tasks from all of them
            // (MainThreadSchedulerImpl / SequenceManager), so a page that
            // keeps loading or evaluating modules never starves its Window
            // (its fetch() and XMLHttpRequest completions included).
            let main_window = self.MainFrame().DomWindow();
            let module_turn_open = match (&main_window, ran_popup_task) {
                (Some(window), false) => main_loader.RunScriptTaskTurn(
                    milliseconds,
                    |pipeline, limit| {
                        let (scheduler, executor) = script_runner::DocumentPipeline::Of(pipeline)
                            .SchedulerMut()
                            .expect("RunScriptTaskTurn runs a script pipeline");
                        Ok(window.PumpModuleTasks(scheduler, executor, limit))
                    },
                )?,
                _ => false,
            };
            // Document::ExecuteJavaScriptUrls, the main frame's kNetworking
            // task (each child frame's runs in its loader task turn).
            let main_frame = self.MainFrame().clone();
            if main_frame.HasPendingJavaScriptUrls() {
                main_frame.ExecuteJavaScriptUrls();
            }
            // One task turn of every frame's Window, in frame tree order.
            for frame in self.state.FrameTree().FramesInTreeOrder() {
                let Some(window) = frame.DomWindow() else {
                    continue;
                };
                if Rc::ptr_eq(&frame, &self.MainFrame()) {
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
                        browser_tracing::instant(
                            "fetch",
                            "MainWindowTaskTurnAfterModuleWork",
                            &[],
                        );
                    }
                }
                window.RunTaskTurn(milliseconds);
            }
            // Hosts without a BeginFrameSource treat this task turn as their
            // rendering opportunity. Native hosts dispatch the same queue in
            // Page::UpdateRendering before rAF.
            if self.begin_frame.source.is_none() {
                for frame in self.state.FrameTree().FramesInTreeOrder() {
                    if let Some(window) = frame.DomWindow() {
                        window.DispatchScrollEvents();
                        window.DispatchAnimationFrameEvents();
                    }
                }
            }
            {
                let _trace = browser_tracing::span("lifecycle", "Page.AdvanceNavigations");
                self.state
                    .FrameTree()
                    .RunChildLoaderTaskTurns(milliseconds)?;
            }
            let tasks_done = started.map(|start| start.elapsed());
            self.UpdateFrameAndStartVisibleDeferredImages()?;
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
            self.UpdateCursor();
        }
        // One event-loop task (RunTask; a RunFor budget drives many tasks
        // and reports none).
        if milliseconds == 0.0 {
            self.ReportLongTask(turn_start, std::time::Instant::now());
        }
        result
    }

    /// PerformanceMonitor::DidProcessTask's long-task report
    /// (performance_monitor.cc) to each subscribed WindowPerformance of the
    /// local root's frames: a task longer than kLongTaskObserverThreshold
    /// (50 ms, window_performance.cc:135-136) becomes a longtask entry.
    /// The Page's task turn has no per-task ExecutionContext attribution,
    /// so WindowPerformance::ReportLongTask's SanitizedAttribution answers
    /// "unknown" with no culprit Window (window_performance.cc:525-580,
    /// 610-636): container type "window", no container src, id or name.
    fn ReportLongTask(&self, start: std::time::Instant, end: std::time::Instant) {
        const LONG_TASK_OBSERVER_THRESHOLD: std::time::Duration =
            std::time::Duration::from_millis(50);
        if end.saturating_duration_since(start) <= LONG_TASK_OBSERVER_THRESHOLD {
            return;
        }
        let clock = self.state.CompositorClock();
        let (start_time, end_time) = (clock.InputTime(start), clock.InputTime(end));
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            let Some(window) = frame.DomWindow() else {
                continue;
            };
            window.web_api.ReportPerformanceTimelineEntry(
                webapi::realm_global::PerformanceTimelineReport::LongTask {
                    start_time,
                    end_time,
                    name: "unknown",
                    container_type: "window",
                    container_src: String::new(),
                    container_id: String::new(),
                    container_name: String::new(),
                },
            );
        }
    }
    /// Earliest ordinary Window task deadline. Document/resource, XMLHttpRequest
    /// and fetch() transports and dedicated workers wake the owner through
    /// `SetLoadingWakeCallback` (their posted tasks then report now); this
    /// value covers timers and tasks already runnable.
    pub fn NextTaskDeadline(&self, now: std::time::Instant) -> Option<std::time::Instant> {
        // A frame's posted text-overflow invalidation task is ready now
        // (PageState::RunTextOverflowLayoutInvalidationTasks).
        if self.state.FrameTree().FramesInTreeOrder().iter().any(|frame| {
            frame.CurrentDocument().is_some_and(|doc| {
                !doc.pending_text_overflow_layout_invalidations.borrow().is_empty()
            })
        }) {
            return Some(now);
        }
        let script_deadline = self
            .state
            .FrameTree()
            .FramesInTreeOrder()
            .iter()
            .filter_map(|frame| frame.DomWindow()?.NextTaskDeadline(now))
            .min();
        // The main frame's task turn fires its Document's render-blocking
        // timers (`RunTaskTurn`).
        let render_blocking_deadline = self.state.MainFrame().CurrentDocument().and_then(|doc| {
            doc.document
                .borrow()
                .GetDocument()
                .NextRenderBlockingTimerDeadline()
        });
        // Each frame's FrameCaret blink timer.
        let caret_deadline = self
            .state
            .FrameTree()
            .FramesInTreeOrder()
            .iter()
            .filter_map(|frame| {
                frame.CurrentDocument()?.editing.caret.borrow().NextBlinkDeadline()
            })
            .min();
        // Each frame's DocumentTimelineTiming timer (WakeAfter).
        let animation_deadline = self
            .state
            .FrameTree()
            .FramesInTreeOrder()
            .iter()
            .filter_map(|frame| {
                frame.CurrentDocument()?.animation_engine.borrow().NextServiceDeadline()
            })
            .min();
        [
            script_deadline,
            animation_deadline,
            self.NextGestureDeadline(now),
            render_blocking_deadline,
            caret_deadline,
            self.state.chrome_client.popup_tasks.NextDeadline(),
            self.state
                .FrameTree()
                .intersection_deadline
                .get(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}
