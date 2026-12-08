//! R7 slice S2's part of the frame client's outward clients
//! (`interaction::embedder::frame::{ChromeClient, LocalFrameClient,
//! FrameScheduler}`): the bodies the hit-testing / EventHandler slice needs.
//! The coordinator merges the three slices' parts into the one
//! `impl ChromeClient for FrameClient` (and its LocalFrameClient /
//! FrameScheduler impls), delegating to or inlining these.
use super::*;

#[allow(non_snake_case)]
impl FrameClient {
    /// `InteractionBinding::FrameClients` for this frame: the frame's client
    /// is its ChromeClient (through the local root's widget, as Blink's
    /// Page::GetChromeClient), LocalFrameClient and FrameScheduler.
    pub(super) fn FrameClients(self: &Rc<Self>) -> interaction::mutation::FrameClients {
        interaction::mutation::FrameClients {
            chrome: self.clone(),
            client: self.clone(),
            scheduler: self.clone(),
        }
    }

    /// ChromeClient::InteractionTextSettings: Page::GetSettings's editing
    /// behavior and the platform UI locale (Settings::GetEditingBehaviorType,
    /// Platform::DefaultLocale), as the embedder installed them
    /// (`Page::SetInteractionTextSettings`). None while the frame has no
    /// Page or the embedder installed none.
    pub(super) fn PageInteractionTextSettings(
        &self,
    ) -> Option<interaction::embedder::hit_test::InteractionTextSettings> {
        let page = self.Page()?;
        let settings = page.interaction_text_settings.borrow().clone();
        settings
    }
}
