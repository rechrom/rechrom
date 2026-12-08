//! The Page's ChromeClient output routing (ChromeClientImpl): the engine's
//! ChromeClient effects reach the embedder's PageClient, and the form
//! controls' validation requests reach the Page's ValidationMessageClient in
//! Interaction. SelectType's frame services and lifecycle owner run in
//! Interaction over each frame's doors.
use super::*;
use interaction::embedder::event_handler::AutoscrollHostEffect;
use interaction::output::ChromeEffect;

impl PageState {
    /// The embedder side of the OutputUnit (ChromeClientImpl,
    /// LocalFrameClientImpl and the AXObjectCache owner). The default
    /// actions' outputs reach the host ChromeClient's form, popup and
    /// accessibility clients; every other ChromeClient effect goes to the
    /// host ChromeClient as it is.
    pub(super) fn ApplyChromeOutput(&self, effect: ChromeEffect) {
        match effect {
            ChromeEffect::DidChangeSelectionInSelectControl { document, select } => {
                self.view_client
                    .borrow_mut()
                    .DidChangeSelectionInSelectControl(document, select);
            }
            // No native popup menu, AXObjectCache or script form tool is
            // attached to this embedding, so these notifications have no
            // receiver (the source's null-client branches).
            ChromeEffect::UpdatePopupFromElement { .. }
            | ChromeEffect::ControlAccessibility { .. }
            | ChromeEffect::CancelActiveScriptTool { .. } => {}
            ChromeEffect::DidResetFormElement { document, form } => {
                self.view_client.borrow_mut().DidResetFormElement(document, form);
            }
            // LocalFrameClient::DidUpdateCurrentHistoryItem: the joint entry
            // is the main frame's item tree.
            ChromeEffect::DidUpdateCurrentHistoryItem { .. } => {
                use loader::LocalFrameClient as _;
                self.MainFrame().Client().DidUpdateCurrentHistoryItem();
            }
            // ListedElement's report: ValidationMessageClientImpl::
            // ShowValidationMessage / HideValidationMessage on the Page's
            // client, for the control's frame (any frame of the Page).
            ChromeEffect::ShowValidationMessage {
                document,
                anchor,
                message,
                sub_message,
            } => self
                .interaction_engine
                .Focus()
                .ValidationMessageClient()
                .ShowValidationMessage(document, anchor, &message, &sub_message),
            ChromeEffect::HideValidationMessage { document, anchor } => self
                .interaction_engine
                .Focus()
                .ValidationMessageClient()
                .HideValidationMessage(document, anchor),
            // ChromeClientImpl::AutoscrollStart / AutoscrollFling /
            // AutoscrollEnd and WebFrameWidgetImpl::
            // NotifyAutoscrollForSelectionInMainFrame: the widget host runs
            // the middle-click autoscroll UI.
            ChromeEffect::AutoscrollStart { position, .. } => self
                .view_client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollStart { position }),
            ChromeEffect::AutoscrollFling { velocity, .. } => self
                .view_client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollFling { velocity }),
            ChromeEffect::AutoscrollEnd { .. } => self
                .view_client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollEnd),
            ChromeEffect::AutoscrollForSelectionInMainFrame { active, .. } => self
                .view_client
                .borrow_mut()
                .DidAutoscroll(AutoscrollHostEffect::AutoscrollSelectionActive(active)),
            effect => self.view_client.borrow_mut().DidEventHandlerChromeEffect(effect),
        }
    }

    /// The Page's ValidationMessageClient overlay reaches the embedder's
    /// validation bubble and AXObjectCache notification (ChromeClient's
    /// validation-message popup).
    pub(super) fn InstallValidationMessageSink(self: &Rc<Self>) {
        let state = Rc::downgrade(self);
        self.interaction_engine
            .Focus()
            .ValidationMessageClient()
            .SetSink(Rc::new(move |output: interaction::embedder::focus::ValidationMessageOutput| {
                let Some(state) = state.upgrade() else {
                    return;
                };
                match output {
                    interaction::embedder::focus::ValidationMessageOutput::Update(update) => {
                        state.view_client.borrow_mut().DidChangeValidationMessage(update)
                    }
                    interaction::embedder::focus::ValidationMessageOutput::Visibility(event) => {
                        state
                            .view_client
                            .borrow_mut()
                            .DidChangeValidationMessageVisibility(event)
                    }
                }
            }));
    }
}
