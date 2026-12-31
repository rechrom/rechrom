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
        attach: local_frame::LocalFrame::AttachInteraction,
        service: |handler, input| handler.DispatchScheduledInput(input),
        sample_top_edge: Page::UpdateTopFixedColor,
    };

    pub(super) fn engine(&self) -> &dyn interaction::embedder::IInteractionEngine {
        self.engine.as_ref()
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
