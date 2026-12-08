//! Script evaluation and the Page's task turns.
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
        // Runtime.evaluate is a browser task boundary. Admit ready network and
        // decode completions before script observes document.fonts/images;
        // otherwise a DevTools-driven readiness loop can see "loading"
        // forever while the completed resource waits for an unrelated wake.
        self.PumpLoading()?;
        let Some(scripts) = &mut self.scripts else {
            return Ok(JavaScriptResult::Failure(
                javascript::javascript_runtime::JavaScriptExceptionKind::kRuntimeError,
                "No JavaScript runtime",
                "",
                0,
                0,
            ));
        };
        let result = if inspector {
            scripts.EvaluateForInspector(source, source_name)?
        } else {
            scripts.Evaluate(source, source_name)?
        };
        self.UpdateFrameAndStartVisibleDeferredImages()?;
        Ok(result)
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
        trace.set("loading", self.loader_engine.Query().IsLoading() as u8 as f64);
        let prologue_trace = browser_tracing::span("lifecycle", "Page.TaskTurnPrologue");
        self.state.RunTextOverflowLayoutInvalidationTasks();
        {
            // IntersectionObserverController::DeliverNotifications posted on
            // kInternalIntersectionObserver: the root Window's callbacks run
            // in its invocation.
            let domain = self.state.FrameTree().clone();
            match &mut self.scripts {
                Some(scripts) => scripts.RunIntersectionTask(&domain),
                None => domain.RunIntersectionTask(),
            }
        }
        self.state.FrameTree().RunFormStateTask();
        self.RunGestureTimeouts()?;
        if self.begin_frame.source.is_none() {
            self.FlushFrameInputs()?;
        }
        self.loader_engine.Apply(loader::LoaderMutation::BeginTaskTurn { milliseconds: milliseconds }).expect("loader input cannot fail");
        drop(prologue_trace);
        let result = (|| {
            self.state
                .main.Current().document
                .borrow()
                .GetDocument()
                .FireDueRenderBlockingTimers(std::time::Instant::now());
            let started = browser_tracing::profile_input()
                .then(std::time::Instant::now);
            let was_loading = self.loader_engine.Query().IsLoading();
            self.PumpLoading()?;
            // A clean frame does not imply that late image/font requests have no
            // work. Continue their transport/completion lifecycle after window load.
            if !was_loading
                && (self.resources.HasPendingStyleSheets()
                    || self.resources.HasPendingImages()
                    || self.resources.HasPendingFonts()
                    || self.resources.HasPendingRawResources())
            {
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
            let run_host_tasks = if !ran_popup_task {
                if let Some(scripts) = &mut self.scripts {
                    self.loader_engine.RunScriptTaskTurn(
                        milliseconds,
                        |pipeline, limit| {
                            let (scheduler, executor) = script_runner::DocumentPipeline::Of(pipeline)
                                .SchedulerMut()
                                .expect("RunScriptTaskTurn runs a script pipeline");
                            scripts.PumpModuleTasks(scheduler, executor, limit)
                        },
                    )?
                } else {
                    false
                }
            } else {
                false
            };
            if run_host_tasks {
                self.scripts
                    .as_deref_mut()
                    .expect("host tasks require a script environment")
                    .RunHostTaskTurn(milliseconds)?;
            }
            // Hosts without a BeginFrameSource treat this task turn as their
            // rendering opportunity. Native hosts dispatch the same queue in
            // Page::UpdateRendering before rAF.
            if self.begin_frame.source.is_none() {
                if self.state.HasPendingScrollEvents() {
                    self.state.ApplyPendingScrollUpdates(self.frame.as_mut());
                }
                if let Some(scripts) = &mut self.scripts {
                    scripts.DispatchPendingScrollEvents();
                }
            }
            {
                let _trace = browser_tracing::span("lifecycle", "Page.AdvanceNavigations");
                self.state
                    .FrameTree()
                    .AdvanceNavigations(milliseconds)?;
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
        self.loader_engine.Apply(loader::LoaderMutation::EndTaskTurn).expect("loader input cannot fail");
        {
            let _trace = browser_tracing::span("lifecycle", "Page.UpdateCursor");
            self.UpdateCursor();
        }
        result
    }
    /// Earliest ordinary Window task deadline. Document/resource transports
    /// wake the owner through `SetLoadingWakeCallback`; this value covers
    /// timers and the remaining poll-based Window task sources.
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
            .scripts
            .as_ref()
            .and_then(|scripts| scripts.NextTaskDeadline(now));
        let render_blocking_deadline = self
            .state
            .main.Current().document
            .borrow()
            .GetDocument()
            .NextRenderBlockingTimerDeadline();
        let caret_deadline = self.state.main.Current().editing.caret.borrow().NextBlinkDeadline();
        [
            script_deadline,
            self.NextGestureDeadline(now),
            render_blocking_deadline,
            caret_deadline,
            self.state.popup_tasks.NextDeadline(),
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
