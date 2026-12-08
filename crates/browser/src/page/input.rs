//! Page input: host input dispatch, caret, cursor and the input-side setters.
use super::*;

/// Host input dispatch, caret and cursor.
impl Page {
    // cpp: browser/browser.cc:894-903
    pub fn Dispatch(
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
        self.CompleteLifecycleForImmediateInput()?;
        let started = browser_tracing::profile_input().then(std::time::Instant::now);
        let result = self.DispatchInputWithoutLifecycle(input)?;
        let dispatched = started.map(|start| start.elapsed());
        self.UpdateFrameAndStartVisibleDeferredImages()?;
        self.UpdateCursor();
        if let Some(start) = started {
            eprintln!(
                "page-input-profile dispatch_ms={:.3} lifecycle_cursor_ms={:.3}",
                dispatched.unwrap().as_secs_f64() * 1000.0,
                (start.elapsed() - dispatched.unwrap()).as_secs_f64() * 1000.0
            );
        }
        Ok(result)
    }
    pub(super) fn DispatchInputWithoutLifecycle(
        &mut self,
        input: &::interaction::input_events::InputEvent,
    ) -> io::Result<::interaction::output::InteractionResult> {
        self.DispatchInputWithoutLifecyclePacket(input, None)
    }

    /// One root-frame engine turn for a Page without a script realm: the
    /// frame's own listeners are in scope.
    pub(super) fn AdvanceRootInteractionWithoutScript(
        &self,
        mutation: interaction::mutation::InteractionMutation<'_>,
        fragments: PaintFragmentCursor<'_>,
    ) -> Result<interaction::output::InteractionResult, interaction::output::InteractionError>
    {
        let root = self.state.FrameTree().root;
        self.state.interaction_engine.Apply(
            root,
            mutation,
            interaction::mutation::TurnScope {
                document: &self.state.MainDocument().document.Handle(),
                fragments: Some(interaction::mutation::InteractionFragmentSource::new(
                    fragments,
                    &paint_skia::path_hit_test::SkiaPathHitTestFactory,
                )),
            }
            .into(),
        )
    }
    pub(super) fn RecomputeMouseHoverStateWithoutLifecycle(&mut self) -> io::Result<()> {
        self.EnsureInteractionScrollOwners();
        let frame = self
            .frame
            .as_ref()
            .ok_or_else(|| io::Error::other("cannot update hover before the first frame"))?;
        let fragments = PaintFragmentCursor::FromHandle(&frame.fragments);
        if let Some(scripts) = &mut self.scripts {
            scripts.RecomputeMouseHoverState(fragments)?;
        } else {
            self.AdvanceRootInteractionWithoutScript(
                interaction::mutation::InteractionMutation::RecomputeMouseHoverState,
                fragments,
            )
            .map_err(|error| io::Error::other(format!("native synthetic hover: {error:?}")))?;
            self.state
                .CompleteFormSubmissions(&self.interaction, &self.state.MainDocument().document.Handle());
        }
        self.state
            .FrameTree()
            .CompleteChildInputEffects();
        if self.interaction.TakeUnbufferedInputRequest()
            || self
                .state
                .FrameTree()
                .TakeChildUnbufferedInputRequest()
        {
            self.MainThreadEventQueue().RequestUnbufferedInputEvents();
        }
        Ok(())
    }

    pub(super) fn DispatchInputWithoutLifecyclePacket(
        &mut self,
        input: &::interaction::input_events::InputEvent,
        packet: Option<interaction::input_events::BorrowedInputPacket<'_>>,
    ) -> io::Result<::interaction::output::InteractionResult> {
        self.DispatchInputWithoutLifecyclePacketFromBrowser(input, packet, false)
    }
    pub(super) fn DispatchInputWithoutLifecyclePacketFromBrowser(
        &mut self,
        input: &::interaction::input_events::InputEvent,
        packet: Option<interaction::input_events::BorrowedInputPacket<'_>>,
        browser_gesture_dispatched: bool,
    ) -> io::Result<::interaction::output::InteractionResult> {
        if let interaction::input_events::InputEvent::Gesture(gesture) = input {
            if self.external_compositor && !browser_gesture_dispatched {
                self.state
                    .PostCompositorTask(CompositorThreadTask::Gesture(gesture.clone()));
                return Ok(interaction::output::InteractionResult::default());
            }
            if self.interaction.WillHandleCursorControlGesture(gesture) {
                return Ok(interaction::output::InteractionResult { input_result: Some(interaction::output::WebInputEventResult::kHandledSuppressed), ..Default::default() });
            }
            if gesture.GetType() == interaction::input_events::web::Type::kGestureDoubleTap {
                self.HandleDoubleTapZoom(gesture)?;
                return Ok(interaction::output::InteractionResult { input_result: Some(interaction::output::WebInputEventResult::kHandledSystem), ..Default::default() });
            }
            if gesture.IsScrollEvent() {
                self.RouteGestureScrollToImpl(gesture)?;
                return Ok(interaction::output::InteractionResult::default());
            }
        }
        self.interaction.ValidateInput(input).map_err(|error| {
            io::Error::other(format!("required native interaction input port: {error:?}"))
        })?;
        if let ::interaction::input_events::InputEvent::Mouse(event) = input {
            self.cursor_position =
                if event.r#type == ::interaction::input_events::MouseEventType::kLeave {
                    None
                } else {
                    Some(event.position)
                };
        }

        // Chromium sends a non-blocking wheel gesture to cc first. DOM still
        // receives the same event, marked with the impl-thread disposition, so
        // its default action does not apply the delta a second time. Regions
        // with a cancelable listener are assigned wholly to the main thread.
        let dispatch_profile = browser_tracing::profile_input()
            .then(std::time::Instant::now);
        let mut routed_input = input.clone();
        let mut compositor_wheel = CompositorWheelResult::default();
        if let ::interaction::input_events::InputEvent::Wheel(wheel) = &mut routed_input {
            // A browser/compositor ingress may already carry the impl-thread
            // disposition.  DOM dispatch must observe that same event without
            // injecting its delta into cc a second time; the later typed
            // ScrollOffsetChanged acknowledgement reflects the actual result.
            if !self.external_compositor
                && !wheel.compositor_owned
                && wheel.compositor_ack.is_empty()
            {
                compositor_wheel = self.state.WithResidentSynchronousPresenter(
                    |presenter, main| presenter.Wheel(main, wheel),
                )?;
                wheel.compositor_owned = compositor_wheel.compositor_owned;
                wheel.compositor_nonblocking = compositor_wheel.dom_ack.is_none();
                if let Some(request) = compositor_wheel.dom_ack {
                    wheel.compositor_ack.push(request);
                }
            }
        }
        let compositor_done = dispatch_profile.map(|start| start.elapsed());

        self.EnsureInteractionScrollOwners();
        let frame = self
            .frame
            .as_ref()
            .ok_or_else(|| io::Error::other("cannot dispatch input before the first frame"))?;
        let fragments = PaintFragmentCursor::FromHandle(&frame.fragments);
        let result = if let Some(scripts) = &mut self.scripts {
            scripts.Dispatch(&routed_input, fragments, packet)?
        } else {
            let result = self.AdvanceRootInteractionWithoutScript(
                interaction::mutation::InteractionMutation::Input {
                    input: &routed_input,
                    packet,
                },
                fragments,
            );
            let result =
                result.map_err(|error| io::Error::other(format!("native input: {error:?}")))?;
            self.state
                .CompleteFormSubmissions(&self.interaction, &self.state.MainDocument().document.Handle());
            result
        };
        self.state
            .FrameTree()
            .CompleteChildInputEffects();
        if self.interaction.TakeUnbufferedInputRequest()
            || self
                .state
                .FrameTree()
                .TakeChildUnbufferedInputRequest()
        {
            self.MainThreadEventQueue().RequestUnbufferedInputEvents();
        }
        if packet.is_none() {
            self.MainThreadEventQueue().DidDispatchImmediateInput(input);
        }
        let dom_done = dispatch_profile.map(|start| start.elapsed());

        if self.state.scroll_finished_hover_dirty.replace(false) {
            self.hover_state_dirty = true;
        }

        if !result.default_prevented {
            if let ::interaction::input_events::InputEvent::Wheel(_) = &routed_input {
                if compositor_wheel.compositor_owned {
                    self.ApplyCompositorWheelEffects(compositor_wheel.effects)?;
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
            if packet.is_none() || !self.external_compositor {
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
        self.UpdateCaret(restart);
        Ok(result)
    }
    /// Host view activation is independent of the DOM's focused element.
    pub(crate) fn SetActive(&mut self, active: bool) -> io::Result<()> {
        if !active {
            self.interaction
                .Apply(
                    interaction::mutation::InteractionMutation::CaptureMouseEventsToWidget(false),
                    interaction::mutation::TurnScope::Document(&self.state.MainDocument().document.Handle()),
                )
                .unwrap_or_else(|error| panic!("{error}"));
        }
        if self.active != active || !self.active_state_published {
            self.active = active;
            self.active_state_published = true;
            self.state.page_focused.set(active);
            let document = self.state.MainDocument().document.Handle();
            self.interaction
                .Apply(
                    interaction::mutation::InteractionMutation::SetPageActive(active),
                    interaction::mutation::TurnScope::Document(&document),
                )
                .unwrap_or_else(|error| panic!("{error}"));
            if !active {
                self.state.HideValidationMessage();
            }
            self.UpdateCaret(true);
            self.UpdateFrameAndStartVisibleDeferredImages()?;
        }
        Ok(())
    }
    pub fn Caret(&self) -> Option<CaretGeometry> {
        self.CurrentPaintArtifact()
            .and_then(|artifact| artifact.caret)
    }
    pub fn TextInputState(&self) -> Option<interaction::queries::TextInputState> {
        self.interaction
            .Query()
            .TextInputState(&self.state.MainDocument().document.Handle())
    }
    /// FrameCaret::UpdateAppearance, DragCaret and LayoutSelection::Commit's
    /// paint invalidation (frame_caret.cc, layout_selection.cc), run by the
    /// frame's Interaction once per lifecycle and per input; `restart`
    /// restarts the caret blink (FrameCaret::ResetBlinking).
    pub(super) fn UpdateCaret(&mut self, restart: bool) {
        self.state
            .interaction_engine
            .UpdateAppearance(self.state.FrameTree().root, restart);
    }
    pub fn Cursor(&self) -> Cursor {
        self.state.interaction_engine.HitTesting().CurrentCursor()
    }
    /// Platform/default-locale and WebPreferences inputs for the frame's
    /// editing behavior. Neither value is derived from author document state.
    /// The embedding supplies native process-global kill-ring operations.
    /// Shared host file reader for native File controls, including session
    /// history restoration. File bytes remain lazy and outside Interaction.
    pub(crate) fn SetNativeFileReader(&self, reader: Arc<dyn fileapi::NativeFileReader>) {
        *self.state.native_file_reader.borrow_mut() = Some(reader.clone());
        if let Some(controller) = &self.form_controller {
            controller.SetFileReader(reader.clone());
        }
        if let Some(interaction) = self.state.MainDocument().popup_interaction.borrow().upgrade() {
            interaction.SetFormStateFileReader(reader.clone());
        }
        for frame in self.state.FrameTree().frames.borrow().values() {
            if let Some(runtime) = frame.runtime.borrow().as_ref() {
                if let Some(controller) =
                    runtime.document.borrow().GetDocument().FormController()
                {
                    controller.SetNativeFileReader(reader.clone());
                }
            }
        }
    }
    pub(crate) fn SetKillRing(
        &self,
        ring: Rc<dyn interaction::embedder::editing::KillRingPlatform>,
    ) {
        *self.state.kill_ring.borrow_mut() = Some(ring.clone());
        self.interaction
            .Bind(interaction::mutation::InteractionBinding::KillRing(ring));
    }
    pub(crate) fn SetInteractionTextSettings(
        &mut self,
        editing_behavior: interaction::embedder::editing::EditingBehaviorType,
        ui_locale: &std::ffi::CStr,
        smart_insert_delete_enabled: bool,
    ) {
        *self.state.interaction_text_settings.borrow_mut() = Some(
            interaction::embedder::hit_test::InteractionTextSettings {
                editing_behavior,
                smart_insert_delete_enabled,
                ui_locale: ui_locale.to_owned(),
            },
        );
    }
    /// Locale's native format/symbol data. DateTimeEdit behavior and retained
    /// partial values remain owned by Interaction, independent of this host.
    pub(crate) fn SetTemporalInputLocale(
        &mut self,
        locale: interaction::embedder::forms::TemporalInputLocaleData,
    ) {
        self.interaction
            .FormControlState()
            .SetTemporalInputLocale(Rc::new(locale));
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
        self.state.context_menu_widget_geometry.set(Some(geometry));
        Ok(())
    }

    /// Source RenderWidgetHostViewBase::SetSystemCursorSize, cc:526-530.
    /// The native host reports DIP dimensions and republishes on OS cursor
    /// settings changes; layout zoom and device scale do not alter this input.
    pub(crate) fn SetSystemCursorSize(&mut self, width_dip: f32, height_dip: f32) -> io::Result<()> {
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
            self.UpdateCursorFeedback(true);
        }
        Ok(())
    }
    pub fn FocusedNodeId(&self) -> Option<u64> {
        self.state.MainDocument().interaction_state.borrow().focused_element.map(dom::Element::Id)
    }
    pub(super) fn UpdateCursor(&mut self) {
        self.UpdateCursorFeedback(false);
    }
    /// EventHandler::UpdateCursor of the local root, in Interaction (its
    /// HitTestCache proof coalesces repeated updates of a clean tree under an
    /// unchanged point). A lifecycle that is not clean yet keeps the
    /// synthetic hover armed, so the next clean BeginFrame retries.
    pub(super) fn UpdateCursorFeedback(&mut self, force: bool) {
        // SelectCursor's resize and autoscroll branches read the frame's
        // ScrollManager.
        self.EnsureInteractionScrollOwners();
        let mut image_failures = Vec::new();
        let update = self
            .state
            .interaction_engine
            .EventHandling()
            .Page()
            .UpdateCursor(self.state.FrameTree().root, force, &mut image_failures);
        for failure in image_failures {
            eprintln!(
                "rechrom-cursor-image-error\t{}",
                serde_json::json!({
                    "url": self.URL(), "resource_id": failure.resource_id,
                    "kind": format!("{:?}", failure.kind), "message": failure.message,
                })
            );
        }
        use interaction::embedder::event_handler::CursorUpdate;
        match update {
            CursorUpdate::Coalesced | CursorUpdate::Updated | CursorUpdate::Overridden => {}
            CursorUpdate::NotReady => {
                if self.cursor_position.is_some() {
                    self.hover_state_dirty = true;
                    self.RequestBeginFrameIfNeeded();
                }
            }
            CursorUpdate::Failed(error) => {
                eprintln!(
                    "rechrom-cursor-error\t{}",
                    serde_json::json!({
                        "url": self.URL(), "error": format!("{error:?}"),
                    })
                );
            }
        }
    }
}
