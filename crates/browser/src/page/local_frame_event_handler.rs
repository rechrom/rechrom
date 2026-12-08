//! The child frame's EventHandler binding. The frame tree, the frames'
//! EventHandler identities, user activation, tooltips and the cursor are
//! Interaction's (its `PageEventHandlerFrameDomain` over the frame tree's
//! FrameHost); the frame's client serves only the upward ChromeClient calls
//! (native_event_handler_host.rs).
use super::local_frame::FrameTree;
use super::*;

impl FrameTree {
    pub(super) fn BindChildEventHandler(self: &Rc<Self>, token: u64) {
        assert_ne!(token, self.root);
        let Some(engine) = self.FocusInteraction(token) else {
            return;
        };
        engine.Bind(interaction::mutation::InteractionBinding::AnchorNavigationHost(
            self.AnchorNavigationHost(token)
                .map(|host| host as Rc<dyn interaction::mutation::AnchorNavigationHost>),
        ));
        if engine.NativeFrameSource().is_some() {
            return;
        }
        let document = self
            .Document(token)
            .expect("current child input Document")
            .Handle();
        engine.SetEventHandlerEmbedding(
            &document,
            super::native_event_handler_host::NativeEventHandlerEmbedding::new(self, token),
        );
    }
}
