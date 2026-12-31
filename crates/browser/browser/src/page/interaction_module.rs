//! Register the Page's interaction engine and bind the widget and frame callbacks.
use super::*;

type AttachInteraction = fn(
    &Rc<local_frame::LocalFrame>,
    &Rc<FrameDocument>,
    &dyn interaction::embedder::IInteractionEngine,
);

/// The same engine and its Page entry points serve every frame and
/// navigation. A preview retains neither the instance nor its callbacks.
pub struct InteractionModule {
    engine: Box<dyn interaction::embedder::IInteractionEngine>,
    entries: &'static InteractionEntries,
}

struct InteractionEntries {
    bind:
        fn(&Rc<PageState, crate::MemoryAllocator>, &dyn interaction::embedder::IInteractionEngine),
    attach: AttachInteraction,
    service: input::ServiceInput,
    sample_top_edge: fn(&Page, &dyn interaction::embedder::IInteractionEngine) -> io::Result<()>,
}

impl Default for InteractionModule {
    fn default() -> Self {
        Self::new(Box::new(interaction::InteractionEngine::default()))
    }
}

impl From<interaction::embedder::components::InteractionComponents> for InteractionModule {
    fn from(components: interaction::embedder::components::InteractionComponents) -> Self {
        Self::new(Box::new(interaction::InteractionEngine::new(components)))
    }
}

impl InteractionModule {
    pub fn new(engine: Box<dyn interaction::embedder::IInteractionEngine>) -> Self {
        Self {
            engine,
            entries: &Self::ENTRIES,
        }
    }

    const ENTRIES: InteractionEntries = InteractionEntries {
        bind: PageState::BindInteraction,
        attach: local_frame::LocalFrame::AttachInteraction,
        service: |handler, input| handler.DispatchScheduledInput(input),
        sample_top_edge: Page::UpdateTopFixedColor,
    };

    pub(super) fn BindPage(&self, page: &Rc<PageState, crate::MemoryAllocator>) {
        (self.entries.bind)(page, self.engine.as_ref());
    }

    pub(super) fn BindWidget(
        &self,
        clock: Arc<PageCompositorExecutor>,
        preferences: platform::InputPreferences,
        display: Option<(i32, i32)>,
    ) {
        self.engine
            .Bind(interaction::mutation::PageBinding::Widget { clock, preferences });
        if let Some((width, height)) = display {
            self.engine
                .WidgetInput()
                .SetGestureDisplaySize(width, height);
        }
    }

    pub(super) fn Input<'turn, 'page>(
        &'page self,
        lifecycle: &'turn mut lifecycle::PageLifecycle<'page>,
    ) -> input::WidgetInputHandler<'turn, 'page> {
        input::WidgetInputHandler {
            lifecycle,
            engine: self.engine.as_ref(),
            queue: self.engine.WidgetInput(),
            service: self.entries.service,
        }
    }

    pub(super) fn Attach(&self, frame: &Rc<local_frame::LocalFrame>, doc: &Rc<FrameDocument>) {
        (self.entries.attach)(frame, doc, self.engine.as_ref());
    }

    pub(super) fn SampleTopEdge(&self, page: &Page) -> io::Result<()> {
        (self.entries.sample_top_edge)(page, self.engine.as_ref())
    }
}

impl PageState {
    pub(super) fn InteractionEngine(
        &self,
    ) -> Option<&dyn interaction::embedder::IInteractionEngine> {
        self.interaction
            .as_ref()
            .map(|registered| registered.engine.as_ref())
    }

    pub(super) fn ApplyPageInteraction(
        &self,
        mutation: interaction::mutation::PageInteractionMutation<'_>,
    ) {
        if let Some(engine) = self.InteractionEngine() {
            engine.ApplyPage(mutation);
        }
    }

    pub(super) fn BindInteraction(
        state: &Rc<Self, crate::MemoryAllocator>,
        engine: &dyn interaction::embedder::IInteractionEngine,
    ) {
        // WebFrameWidgetImpl::SetCursor: cursor changes reach the embedder.
        let cursor_state = Rc::downgrade(state);
        engine.Bind(interaction::mutation::PageBinding::Cursor(Rc::new(
            move |cursor| {
                if let Some(state) = cursor_state.upgrade() {
                    state.view_client.borrow_mut().DidChangeCursor(cursor);
                }
            },
        )));
        // ChromeClientImpl: the engine's ChromeClient effects reach the
        // embedder's ChromeClient as they are emitted.
        let chrome_state = Rc::downgrade(state);
        engine.Bind(interaction::mutation::PageBinding::Chrome(Rc::new(
            move |effect| {
                if let Some(state) = chrome_state.upgrade() {
                    state.ApplyChromeOutput(effect);
                }
            },
        )));
        // The Page's one Interaction output sink: each frame's EventHandler
        // and Editor outputs reach the frame that produced them.
        let output_state = Rc::downgrade(state);
        engine.SetOutput(Rc::new(
            move |frame: u64, output: interaction::output::InteractionOutput| {
                if let Some(state) = output_state.upgrade() {
                    state.ApplyInteractionOutput(frame, output);
                }
            },
        ));
        // The Page's ValidationMessageClient host and markup host,
        // before the first frame attaches.
        Self::InstallValidationMessageSink(state, engine);
        frame_selection_host::InstallMarkupHost(
            engine,
            state.FrameTree(),
            state.FrameEnvironment().font_components.clone(),
        );
    }
}
