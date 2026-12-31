//! Page input: host input dispatch, caret, cursor and the input-side setters.
use super::*;

/// Work submitted by the shared task and frame pumps. The registered
/// module owns the dispatch code, including the synchronous impl route.
pub(super) enum ScheduledInput {
    Task { flush: bool },
    BeginFrame,
    Impl(InputToImpl),
}

pub(super) type ServiceInput = fn(&mut WidgetInputHandler<'_, '_>, ScheduledInput) -> io::Result<()>;

/// WidgetBaseInputHandler and the local root's main-thread input queue
/// (widget_base_input_handler.cc:235-385, web_frame_widget_impl.cc:3459).
/// The queue owns packet lifetimes. A dispatch borrows the current rendering
/// opportunity for hit testing and invalidation, never the embedding Page.
pub(super) struct WidgetInputHandler<'turn, 'page> {
    pub(super) lifecycle: &'turn mut lifecycle::PageLifecycle<'page>,
    pub(super) engine: &'page dyn interaction::embedder::IInteractionEngine,
    pub(super) service: ServiceInput,
    pub(super) queue: interaction::input_events::WidgetInput<'page>,
}

impl WidgetInputHandler<'_, '_> {
    pub(super) fn Service(&mut self, input: ScheduledInput) -> io::Result<()> {
        (self.service)(self, input)
    }
}

impl<'page> lifecycle::PageLifecycle<'page> {
    pub(super) fn OptionalInput(&mut self) -> Option<WidgetInputHandler<'_, 'page>> {
        Some(self.state.interaction.as_ref()?.Input(self))
    }

    pub(super) fn Input(&mut self) -> io::Result<WidgetInputHandler<'_, 'page>> {
        self.OptionalInput().ok_or_else(|| io::Error::new(
            io::ErrorKind::Unsupported, "this Page has no interaction module",
        ))
    }
}

/// Host input dispatch, caret and cursor.
impl Page {
    /// The main frame's LocalDOMWindow (LocalFrame::DomWindow); None for a
    /// scriptless Page.
    pub(super) fn MainWindow(&self) -> Option<Rc<LocalDOMWindow>> {
        self.state.MainFrame().DomWindow()
    }
    /// One turn of the local root's Interaction started from outside script
    /// (a widget task, a drag, a BeginFrame step) in the root Window's realm
    /// (`PageState::WithFrameTurn`).
    pub(super) fn RootFrameTurn(
        &self,
        mutation: interaction::mutation::InteractionMutation<'_>,
    ) -> io::Result<interaction::output::InteractionResult> {
        let root = self.state.FrameTree().root;
        self.state
            .WithFrameTurn(root, |engine, document, script| {
                engine.Apply(
                    root,
                    mutation,
                    interaction::mutation::TurnScope::Document(document).WithScript(script),
                )
            })
            .ok_or_else(|| io::Error::other("the main frame has no Document"))?
            .map_err(|error| io::Error::other(error.to_string()))
    }
    // cpp: browser/browser.cc:894-903
    pub fn Dispatch(
        &mut self,
        input: &::interaction::input_events::InputEvent,
    ) -> io::Result<::interaction::output::InteractionResult> {
        self.Lifecycle().Input()?.Dispatch(input)
    }

    /// Host view activation is independent of the DOM's focused element.
    /// WebFrameWidgetImpl::SetFocus -> WebViewImpl::SetPageFocus: the Page's
    /// FocusController takes the activation and focus.
    pub(crate) fn SetActive(&mut self, active: bool) -> io::Result<()> {
        let Some(interaction) = self.state.RootInteraction() else { return Ok(()) };
        // The local root's Document receives the widget's input.
        let document = self
            .state
            .MainFrame()
            .CurrentDocument()
            .ok_or_else(|| io::Error::other("the main frame has no Document"))?
            .engines.document
            .Handle();
        if !active {
            self.state.widget.CancelVirtualKeyboardRequest();
            interaction
                .Apply(
                    interaction::mutation::InteractionMutation::CaptureMouseEventsToWidget(false),
                    interaction::mutation::TurnScope::Document(&document),
                )
                .unwrap_or_else(|error| panic!("{error}"));
        }
        if self.state.IsPageActive() != active || !self.state.widget.FocusPublished() {
            self.state.widget.DidPublishFocus();
            interaction
                .Apply(
                    interaction::mutation::InteractionMutation::SetPageActive(active),
                    interaction::mutation::TurnScope::Document(&document),
                )
                .unwrap_or_else(|error| panic!("{error}"));
            if !active {
                self.state.ApplyPageInteraction(interaction::mutation::PageInteractionMutation::HideValidationMessageImmediately);
            }
            self.Lifecycle().UpdateFramesAppearance(true);
            self.Lifecycle()
                .UpdateFrameAndStartVisibleDeferredImages()?;
        }
        Ok(())
    }
    pub fn Caret(&self) -> Option<CaretGeometry> {
        self.CurrentPaintArtifact()
            .and_then(|artifact| artifact.caret)
    }
    /// WebFrameWidgetImpl::CalculateSelectionBounds (web_frame_widget_impl.cc).
    /// The IME needs the focus edge even while a range hides the painted bar.
    /// Read existing clean layout only, without forcing another lifecycle.
    pub fn TextInputBounds(&self, state: &interaction::queries::TextInputState) -> Option<CaretRect> {
        use interaction::embedder::editing::{
            CaretBoundsForSelectionForFocus, RevealExtentOption,
        };
        if state.selection.is_empty() {
            return self.Caret().map(|caret| caret.rect);
        }
        let frame = self.state.MainFrame();
        let doc = frame.CurrentDocument()?;
        let binding = frame_view_host::FrameViewHost::Binding(frame)?;
        binding.ReadView(|view| {
            if !view.IsPrePaintClean() {
                return None;
            }
            let document = view.dom.GetDocument();
            let selection = doc.Interaction()?.Query().CurrentSelection(document)?;
            let bounds = CaretBoundsForSelectionForFocus(
                document,
                view.LayoutOutput()?,
                Some(selection),
                RevealExtentOption::kRevealExtent,
                f64::from(view.DeviceScaleFactor().max(1.0)),
            );
            if bounds.height() == 0 {
                return None;
            }
            let origin = view.RootFrameToViewport(view.ConvertToRootFrame(
                gfx::PointF::new(bounds.x() as f32, bounds.y() as f32),
            ));
            Some(CaretRect {
                x: f64::from(origin.x()),
                y: f64::from(origin.y()),
                width: f64::from(bounds.width()) * f64::from(view.PageScaleFactor()),
                height: f64::from(bounds.height()) * f64::from(view.PageScaleFactor()),
            })
        }).ok().flatten()
    }
    /// A host may need to prepare its native text client during the same
    /// gesture. Query the routed widget at contact, without moving focus.
    /// WebFrameWidgetImpl::DidHandleGestureEvent still owns the show request.
    pub fn TextInputTargetAt(
        &mut self,
        point: interaction::input_events::Offset,
    ) -> Option<interaction::queries::TextInputTarget> {
        let hit = self.HitTestNode(point).ok()??;
        let document = self.state.MainFrame().CurrentDocument()?.engines.document.Handle();
        self.state.RootInteraction()?.Query().TextInputTarget(&document, hit)
    }

    pub fn TextInputState(&self) -> Option<interaction::queries::TextInputState> {
        self.state.widget.TextInputInfo()
    }
    /// Only the host publishing IME feedback consumes the widget's request.
    pub fn TakeTextInputState(&self) -> Option<interaction::queries::TextInputState> {
        self.state.widget.TakeTextInputState()
    }
    /// TextControlElement's selectionStart/End/Direction for a Page-backed
    /// text field. Keep direction and UTF-16 offsets when a view is reused.
    pub fn TextControlSelection(
        &self,
        id: u64,
    ) -> Option<interaction::queries::TextControlSelectionSnapshot> {
        let document = self.state.MainFrame().CurrentDocument()?.engines.document.Handle();
        self.state.RootInteraction()?
            .Query()
            .TextControlSelectionSnapshot(&document, id)
    }
    /// Use the same TextControlElement::setSelectionRangeForBinding path as
    /// script (text_control_element.cc:485-496), including FrameSelection.
    pub fn SetTextControlSelection(
        &mut self,
        id: u64,
        selection: interaction::queries::TextControlSelectionSnapshot,
    ) -> io::Result<()> {
        let Some(main) = self.state.MainFrame().CurrentDocument() else {
            return Ok(());
        };
        let document = main.engines.document.Handle();
        let Some(interaction) = main.Interaction() else { return Ok(()) };
        if interaction.SetTextControlSelectionRange(
            &document,
            id,
            selection.start,
            selection.end,
            selection.backward,
        ) {
            self.Lifecycle().UpdateFramesAppearance(true);
            self.Lifecycle().UpdateFrameIfNeeded()?;
        }
        Ok(())
    }
    pub fn Cursor(&self) -> Cursor {
        self.state.InteractionEngine().map(|engine| engine.Query().CurrentCursor()).unwrap_or_default()
    }
    /// Platform/default-locale and WebPreferences inputs for the frame's
    /// editing behavior. Neither value is derived from author document state.
    /// The embedding supplies native process-global kill-ring operations.
    /// Shared host file reader for native File controls, including session
    /// history restoration. File bytes remain lazy and outside Interaction.
    pub(crate) fn SetNativeFileReader(&self, reader: Arc<dyn fileapi::NativeFileReader>) {
        *self.state.chrome_client.native_file_reader.borrow_mut() = Some(reader.clone());
        // Every frame's FormController (Document::GetFormController), the
        // main frame's included.
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(runtime) = frame.runtime.borrow().as_ref() {
                if let Some(controller) = runtime.form_controller.get() {
                    controller.SetFileReader(reader.clone());
                }
                if let Some(controller) = runtime.engines.document.borrow().GetDocument().FormController() {
                    controller.SetNativeFileReader(reader.clone());
                }
            }
        }
    }
    pub(crate) fn SetKillRing(
        &self,
        ring: Rc<dyn interaction::embedder::editing::KillRingPlatform>,
    ) {
        *self.state.chrome_client.kill_ring.borrow_mut() = Some(ring.clone());
        if let Some(interaction) = self.state.RootInteraction() {
            interaction.Bind(interaction::mutation::InteractionBinding::KillRing(ring));
        }
    }
    pub(crate) fn SetInteractionTextSettings(
        &mut self,
        editing_behavior: interaction::embedder::editing::EditingBehaviorType,
        ui_locale: &std::ffi::CStr,
        smart_insert_delete_enabled: bool,
    ) {
        *self.state.settings.interaction_text_settings.borrow_mut() =
            Some(interaction::embedder::hit_test::InteractionTextSettings {
                editing_behavior,
                smart_insert_delete_enabled,
                collation: self.state.settings.collation.clone(),
                ui_locale: icu::intl::TextBreakLocale {
                    locale: ui_locale.to_owned(),
                    word_break: self.state.settings.word_break.clone(),
                },
            });
    }
    /// Locale's native format/symbol data. DateTimeEdit behavior and retained
    /// partial values remain owned by Interaction, independent of this host.
    pub(crate) fn SetTemporalInputLocale(
        &mut self,
        locale: interaction::embedder::forms::TemporalInputLocaleData,
    ) {
        // Locale::DefaultLocale on this document thread: the DateTimeEdit UA
        // shadow tree lays its fields out from the same format values.
        dom::SetDefaultDateTimeEditLocale(Rc::new(dom::DateTimeEditLocale {
            date_format: locale.date_format.clone(),
            month_format: locale.month_format.clone(),
            time_format: locale.time_format.clone(),
            short_time_format: locale.short_time_format.clone(),
            date_time_format: locale.date_time_format.clone(),
            short_date_time_format: locale.short_date_time_format.clone(),
            month_labels: locale.month_labels.clone(),
            short_month_labels: locale.short_month_labels.clone(),
            standalone_month_labels: locale.standalone_month_labels.clone(),
            short_standalone_month_labels: locale.short_standalone_month_labels.clone(),
            ampm_labels: locale.ampm_labels.clone(),
        }));
        let locale = Rc::new(locale);
        *self.state.settings.temporal_input_locale.borrow_mut() = Some(locale.clone());
        if let Some(interaction) = self.state.RootInteraction() {
            interaction.Bind(interaction::mutation::InteractionBinding::TemporalInputLocale(locale));
        }
    }
    /// Native widget ViewRect origin and original device scale, supplied by
    /// the host on moves, display-scale changes and visual-properties updates.
    pub(crate) fn SetContextMenuWidgetGeometry(
        &mut self,
        geometry: interaction::embedder::event_handler::NativeContextMenuWidgetGeometry,
    ) -> io::Result<()> {
        if !geometry.blink_to_dip_scale.is_finite() || geometry.blink_to_dip_scale <= 0.0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid native widget scale",
            ));
        }
        self.state
            .chrome_client
            .context_menu_widget_geometry
            .set(Some(geometry));
        Ok(())
    }

    /// Source RenderWidgetHostViewBase::SetSystemCursorSize, cc:526-530.
    /// The native host reports DIP dimensions and republishes on OS cursor
    /// settings changes; layout zoom and device scale do not alter this input.
    pub(crate) fn SetSystemCursorSize(
        &mut self,
        width_dip: f32,
        height_dip: f32,
    ) -> io::Result<()> {
        if !width_dip.is_finite() || !height_dip.is_finite() || width_dip < 0.0 || height_dip < 0.0
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid native cursor size",
            ));
        }
        let size = interaction::output::SizeF {
            width: width_dip,
            height: height_dip,
        };
        if self.state.system_cursor_size_dip.get() != Some(size) {
            self.state.system_cursor_size_dip.set(Some(size));
            self.Lifecycle().UpdateCursorFeedback(true);
        }
        Ok(())
    }
    /// The main frame Document's focused element (Document::FocusedElement
    /// of Page::MainFrame).
    pub fn FocusedNodeId(&self) -> Option<u64> {
        let main = self.state.MainFrame().CurrentDocument()?;
        let state = main.interaction_state.borrow();
        state.focused_element.map(dom::Element::Id)
    }
}

impl super::lifecycle::PageLifecycle<'_> {
    pub(super) fn UpdateCursor(&mut self) {
        self.UpdateCursorFeedback(false);
    }
    /// EventHandler::UpdateCursor of the local root, in Interaction (its
    /// HitTestCache proof coalesces repeated updates of a clean tree under an
    /// unchanged point). A lifecycle that is not clean yet keeps the
    /// synthetic hover armed, so the next clean BeginFrame retries.
    pub(super) fn UpdateCursorFeedback(&mut self, force: bool) {
        let Some(engine) = self.state.InteractionEngine() else { return };
        let mut image_failures = Vec::new();
        let update = engine.UpdateCursor(self.state.FrameTree().root, force, &mut image_failures);
        for failure in image_failures {
            eprintln!(
                "rechrom-cursor-image-error\t{}",
                serde_json::json!({
                    "url": self.state.MainFrameLoader().Query().CurrentURL(), "resource_id": failure.resource_id,
                    "kind": format!("{:?}", failure.kind), "message": failure.message,
                })
            );
        }
        use interaction::embedder::event_handler::CursorUpdate;
        match update {
            CursorUpdate::Coalesced | CursorUpdate::Updated | CursorUpdate::Overridden => {}
            CursorUpdate::NotReady => {
                // EventHandler::UpdateCursor (event_handler.cc) only selects
                // and sets the cursor; it never marks the hover state dirty.
                // A tree that is not lifecycle-clean has an update pending,
                // and every lifecycle update ends with UpdateCursor, which
                // resolves the cursor then. Marking hover dirty here made the
                // next BeginMainFrame's synthetic move hit-test the stale last
                // known position (after a drag: the drag start) and move
                // :hover/:active back where Chromium leaves them.
            }
            CursorUpdate::Failed(error) => {
                eprintln!(
                    "rechrom-cursor-error\t{}",
                    serde_json::json!({
                        "url": self.state.MainFrameLoader().Query().CurrentURL(), "error": format!("{error:?}"),
                    })
                );
            }
        }
    }
}

#[allow(non_snake_case)]
impl Page {
    /// Page::MainFrame.
    pub(super) fn MainFrame(&self) -> Rc<local_frame::LocalFrame> {
        self.state.MainFrame().clone()
    }
}

impl WidgetInputHandler<'_, '_> {
    pub(super) fn Interaction(&self) -> interaction::Interaction<'static> {
        self.lifecycle
            .state
            .RootInteraction()
            .expect("the main frame's Document is attached")
    }

    fn CompleteInputEffects(&self) {
        self.lifecycle.state.FrameTree().CompleteChildInputEffects();
        if self.Interaction().TakeUnbufferedInputRequest()
            || self
                .lifecycle
                .state
                .FrameTree()
                .TakeChildUnbufferedInputRequest()
        {
            self.queue.RequestUnbufferedInputEvents();
        }
    }

    // cpp: browser/browser.cc:894-903
    pub(super) fn Dispatch(
        &mut self,
        input: &::interaction::input_events::InputEvent,
    ) -> io::Result<::interaction::output::InteractionResult> {
        // Blink input dispatch runs on the Oilpan-owning main thread. Hit
        // testing editable text may materialize a ShapeResult while resolving
        // the caret offset, so the complete input/default-action lifecycle is
        // a managed-heap allocation boundary just like style and layout.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        self.FlushFrameInputs()?;
        // EventHandler hit testing enters resident PaintLayer/fragment owners.
        // Complete the Page lifecycle before lending that lease; queued input
        // already performs this barrier in FlushFrameInputs, while an immediate
        // input may arrive after a DOM/style mutation with no queued samples.
        self.lifecycle.CompleteLifecycleForImmediateInput()?;
        let started = browser_tracing::profile_input().then(std::time::Instant::now);
        let result = self.HandleInputEvent(input, None, false)?;
        let dispatched = started.map(|start| start.elapsed());
        self.lifecycle.UpdateFrameAndStartVisibleDeferredImages()?;
        self.lifecycle.UpdateCursor();
        if let Some(start) = started {
            eprintln!(
                "page-input-profile dispatch_ms={:.3} lifecycle_cursor_ms={:.3}",
                dispatched.unwrap().as_secs_f64() * 1000.0,
                (start.elapsed() - dispatched.unwrap()).as_secs_f64() * 1000.0
            );
        }
        Ok(result)
    }
    /// One input turn of the local root's Interaction (WebFrameWidgetImpl::
    /// HandleInputEvent → EventHandler): the turn runs in the root Window's
    /// realm (`WithFrameTurn`; a scriptless Page's turn reaches no author
    /// listener), and the form submissions it prepared complete in the same
    /// turn once the fragment borrow is released.
    fn RootFrameInputTurn(
        &self,
        mutation: interaction::mutation::InteractionMutation<'_>,
        fragments: PaintFragmentCursor<'_>,
    ) -> Result<interaction::output::InteractionResult, interaction::output::InteractionError> {
        let root = self.lifecycle.state.FrameTree().root;
        self.lifecycle
            .state
            .WithFrameTurn(root, |engine, document, script| {
                let result = engine.Apply(
                    root,
                    mutation,
                    interaction::mutation::TurnScope {
                        document,
                        fragments: Some(interaction::mutation::InteractionFragmentSource::new(
                            fragments,
                            &paint_skia::path_hit_test::SkiaPathHitTestFactory,
                        )),
                        script,
                    },
                );
                engine.CompleteFormSubmissions(
                    root,
                    interaction::mutation::TurnScope::Document(document).WithScript(script),
                )?;
                result
            })
            .unwrap_or(Err(interaction::output::InteractionError::DetachedFrame))
    }
    pub(super) fn RecomputeMouseHoverStateWithoutLifecycle(&mut self) -> io::Result<()> {
        self.engine.EnsureScrollOwners();
        let frame = self
            .lifecycle
            .presentation
            .PresentedFrame(self.lifecycle.state)
            .ok_or_else(|| io::Error::other("cannot update hover before the first frame"))?;
        let fragments = PaintFragmentCursor::FromHandle(&frame.fragments);
        self.RootFrameInputTurn(
            interaction::mutation::InteractionMutation::RecomputeMouseHoverState,
            fragments,
        )
        .map_err(|error| io::Error::other(format!("native synthetic hover: {error:?}")))?;
        self.CompleteInputEffects();
        Ok(())
    }

    // WidgetBaseInputHandler::HandleInputEvent (widget_base_input_handler.cc:
    // 325-328,460-478). Only events that reached dispatch arrive here.
    fn DidHandleInputEvent(
        &self,
        input: &interaction::input_events::InputEvent,
        processed: Option<interaction::output::WebInputEventResult>,
    ) {
        use interaction::input_events::{InputEvent, MouseButton, MouseEventType, TouchEventType};
        use interaction::output::WebInputEventResult;
        let widget = &self.lifecycle.state.widget;
        match input {
            InputEvent::Gesture(event) => widget.DidHandleGestureEvent(event),
            InputEvent::Mouse(event)
                if event.r#type == MouseEventType::kUp && event.button == MouseButton::kPrimary =>
            {
                widget.ShowVirtualKeyboard();
            }
            InputEvent::Touch(event)
                if event.r#type == TouchEventType::kEnd
                    && processed.is_some_and(|r| r != WebInputEventResult::kNotHandled) =>
            {
                widget.ShowVirtualKeyboard();
            }
            _ => {}
        }
    }

    pub(super) fn HandleInputEvent(
        &mut self,
        input: &::interaction::input_events::InputEvent,
        packet: Option<interaction::input_events::BorrowedInputPacket<'_>>,
        browser_gesture_dispatched: bool,
    ) -> io::Result<::interaction::output::InteractionResult> {
        // WidgetInputHandlerManager::DispatchEvent
        // (widget_input_handler_manager.cc:686-695): while the widget defers
        // main-frame updates or commits for the Document's first paint (a
        // navigation committed a new Document whose rendering has not begun),
        // input is dropped and acknowledged kNotConsumed (SuppressEvent,
        // :153-173), not delivered and never an error. The host gate checks
        // this when the event arrives; an event already queued or flushed when
        // a navigation replaces the Document reaches this point with no frame
        // of the new Document, and is suppressed the same way. (Chromium
        // still lets mouse/pointer moves through to keep the pointer position
        // current; Rechrom's hit test needs the new Document's first frame,
        // so a move in that window is dropped too.)
        if self.lifecycle.presentation.CurrentSequence().is_none() {
            browser_tracing::instant("input", "Input Suppressed", &[]);
            return Ok(::interaction::output::InteractionResult::default());
        }
        // WebFrameWidgetImpl::HandleInputEvent (web_frame_widget_impl.cc:
        // 3473-3479): while a drag-and-drop operation is in progress, input
        // events are ignored except PointerCancel and GestureLongPress. The
        // drag host (the OS session, or DevTools' InputHandler::DragController
        // for a protocol-driven drag) owns the pointer until the drag ends.
        if self.lifecycle.state.widget.DoingDragAndDrop() {
            use interaction::input_events::{InputEvent, PointerEventType};
            let passes = match input {
                InputEvent::Pointer(event) => event.r#type == PointerEventType::kCancel,
                InputEvent::Gesture(gesture) => {
                    gesture.GetType() == interaction::input_events::web::Type::kGestureLongPress
                }
                // IME, committed text and focus are not WebInputEvents; they
                // reach the widget through their own mojo paths.
                InputEvent::Composition(_) | InputEvent::TextInput(_) | InputEvent::Focus(_) => {
                    true
                }
                InputEvent::Mouse(_)
                | InputEvent::Touch(_)
                | InputEvent::Wheel(_)
                | InputEvent::Key(_) => false,
            };
            if !passes {
                browser_tracing::instant("input", "Input Suppressed During Drag", &[]);
                return Ok(::interaction::output::InteractionResult {
                    input_result: Some(
                        ::interaction::output::WebInputEventResult::kHandledSuppressed,
                    ),
                    ..Default::default()
                });
            }
        }
        if let interaction::input_events::InputEvent::Gesture(gesture) = input {
            if self.lifecycle.state.widget.IsExternal() && !browser_gesture_dispatched {
                self.lifecycle
                    .state
                    .widget
                    .PostCompositorTask(CompositorThreadTask::Gesture(gesture.clone()));
                return Ok(interaction::output::InteractionResult::default());
            }
            if self.Interaction().WillHandleCursorControlGesture(gesture) {
                return Ok(interaction::output::InteractionResult {
                    input_result: Some(
                        interaction::output::WebInputEventResult::kHandledSuppressed,
                    ),
                    ..Default::default()
                });
            }
            if gesture.GetType() == interaction::input_events::web::Type::kGestureDoubleTap {
                self.HandleDoubleTapZoom(gesture)?;
                return Ok(interaction::output::InteractionResult {
                    input_result: Some(interaction::output::WebInputEventResult::kHandledSystem),
                    ..Default::default()
                });
            }
            if gesture.IsScrollEvent() {
                self.RouteGestureScrollToImpl(gesture)?;
                return Ok(interaction::output::InteractionResult::default());
            }
        }
        self.Interaction().ValidateInput(input).map_err(|error| {
            io::Error::other(format!("required native interaction input port: {error:?}"))
        })?;
        // Chromium sends a non-blocking wheel gesture to cc first. DOM still
        // receives the same event, marked with the impl-thread disposition, so
        // its default action does not apply the delta a second time. Regions
        // with a cancelable listener are assigned wholly to the main thread.
        let dispatch_profile = browser_tracing::profile_input().then(std::time::Instant::now);
        let mut routed_input = input.clone();
        let mut compositor_wheel = CompositorWheelResult::default();
        if let ::interaction::input_events::InputEvent::Wheel(wheel) = &mut routed_input {
            // A browser/compositor ingress may already carry the impl-thread
            // disposition.  DOM dispatch must observe that same event without
            // injecting its delta into cc a second time; the later typed
            // ScrollOffsetChanged acknowledgement reflects the actual result.
            if !self.lifecycle.state.widget.IsExternal()
                && !wheel.compositor_owned
                && wheel.compositor_ack.is_empty()
            {
                compositor_wheel = self.SynchronousCompositorWheel(wheel)?;
                wheel.compositor_owned = compositor_wheel.compositor_owned;
                wheel.compositor_nonblocking = compositor_wheel.dom_ack.is_none();
                if let Some(request) = compositor_wheel.dom_ack {
                    wheel.compositor_ack.push(request);
                }
            }
        }
        let compositor_done = dispatch_profile.map(|start| start.elapsed());

        self.engine.EnsureScrollOwners();
        // WebFrameWidgetImpl::HandleMouseDown (web_frame_widget_impl.cc:
        // 1154-1161): a primary-button press on the page closes the open
        // popup before the press is handled, remembered so a press that
        // reopens the same popup closes it again (cc:1193-1198).
        let primary_down = match &routed_input {
            ::interaction::input_events::InputEvent::Mouse(event) => {
                event.r#type == ::interaction::input_events::MouseEventType::kDown
                    && event.button == ::interaction::input_events::MouseButton::kPrimary
            }
            ::interaction::input_events::InputEvent::Pointer(event) => {
                event.r#type == ::interaction::input_events::PointerEventType::kDown
                    && event.pointer_type == ::interaction::input_events::PointerType::kMouse
                    && event.button == ::interaction::input_events::MouseButton::kPrimary
            }
            _ => false,
        };
        let hidden_popup = if primary_down {
            self.CancelPagePopup()?
        } else {
            None
        };
        // EventHandler's hit test takes LocalFrameView::
        // UpdateLifecycleToPrePaintClean before it reads layout (event_handler.cc
        // HitTestResultAtLocation), so a layout invalidated since the last
        // frame is brought up to date rather than failing the dispatch.
        if self
            .lifecycle
            .presentation
            .PresentedFrame(self.lifecycle.state)
            .is_none()
        {
            let _ = super::lifecycle::UpdateLifecycleToPrePaintClean(self.lifecycle.state);
        }
        let Some(frame) = self
            .lifecycle
            .presentation
            .PresentedFrame(self.lifecycle.state)
        else {
            // No layout of the current Document at all: suppressed as
            // WidgetInputHandlerManager::DispatchEvent does above.
            browser_tracing::instant("input", "Input Suppressed", &[]);
            return Ok(::interaction::output::InteractionResult::default());
        };
        let fragments = PaintFragmentCursor::FromHandle(&frame.fragments);
        let result = self
            .RootFrameInputTurn(
                interaction::mutation::InteractionMutation::Input {
                    input: &routed_input,
                    packet,
                },
                fragments,
            )
            .map_err(|error| io::Error::other(format!("native input: {error:?}")))?;
        if let Some(hidden) = hidden_popup {
            let reopened = *self.lifecycle.state.chrome_client.page_popup.borrow();
            if reopened.is_some_and(|popup| popup == hidden) {
                self.CancelPagePopup()?;
            }
        }
        self.CompleteInputEffects();
        self.DidHandleInputEvent(input, result.input_result);
        if packet.is_none() {
            self.queue.DidDispatchImmediateInput(input);
        }
        let dom_done = dispatch_profile.map(|start| start.elapsed());

        if !result.default_prevented {
            if let ::interaction::input_events::InputEvent::Wheel(_) = &routed_input {
                if compositor_wheel.compositor_owned {
                    self.FindScrollTargetsOnMainThread(compositor_wheel.effects)?;
                    if compositor_wheel.submitted {
                        self.PresentCompositorOnlyFrame();
                    }
                }
            }
        }
        if let ::interaction::input_events::InputEvent::Wheel(wheel) = &routed_input {
            // Production queued wheels ACK each original callback through
            // MainThreadEventQueue, including a detached/no-consumer packet.
            // Inline/direct ingress creates its cc request here instead.
            if packet.is_none() || !self.lifecycle.state.widget.IsExternal() {
                for acknowledgement in
                    ::interaction::output::WheelDOMAcknowledgements(wheel, result.default_prevented)
                {
                    self.RouteImplInput(InputToImpl::WheelDOMAcknowledgement {
                        request: acknowledgement.request,
                        default_prevented: acknowledgement.default_prevented,
                    })?;
                }
            }
        }
        if let (Some(start), Some(compositor), Some(dom)) =
            (dispatch_profile, compositor_done, dom_done)
        {
            if matches!(
                routed_input,
                ::interaction::input_events::InputEvent::Wheel(_)
            ) {
                eprintln!(
                    "page-wheel-dispatch-profile compositor_ms={:.3} dom_ms={:.3} reflect_ms={:.3} total_ms={:.3}",
                    compositor.as_secs_f64() * 1000.0,
                    (dom - compositor).as_secs_f64() * 1000.0,
                    (start.elapsed() - dom).as_secs_f64() * 1000.0,
                    start.elapsed().as_secs_f64() * 1000.0,
                );
            }
        }

        let restart = matches!(
            routed_input,
            ::interaction::input_events::InputEvent::Key(_)
                | ::interaction::input_events::InputEvent::TextInput(_)
                | ::interaction::input_events::InputEvent::Composition(_)
                | ::interaction::input_events::InputEvent::Focus(_)
        ) || matches!(&routed_input, ::interaction::input_events::InputEvent::Mouse(event)
                if event.r#type == ::interaction::input_events::MouseEventType::kDown);
        self.lifecycle.UpdateFramesAppearance(restart);
        Ok(result)
    }
}
