//! The select controls' binding and the Page's ChromeClient output routing.
//! SelectType's frame services and lifecycle owner run in Interaction
//! (`Interaction::BindSelectControls`) over the frame's FrameHost,
//! FrameScheduler and ChromeClient; this assembly only binds the frame.
use super::*;

impl FrameClient {
    /// Binds the select controls of `doc` (the Document the client serves)
    /// to its frame's view, through its frame tree's FrameHost.
    pub(super) fn InstallSelectControlHost(
        self: &Rc<Self>,
        engine: &interaction::Interaction<'static>,
        doc: &FrameDocument,
    ) {
        let frame = self
            .Frame()
            .and_then(|frame| super::frame_view_host::FrameViewHost::Binding(&frame))
            .expect("select controls bind in their frame's tree");
        engine.BindSelectControls(&doc.document.Handle(), frame);
    }
}

impl PageState {
    /// The embedder side of the OutputUnit (ChromeClientImpl,
    /// LocalFrameClientImpl and the AXObjectCache owner). The default
    /// actions' outputs reach the host ChromeClient's form, popup and accessibility
    /// clients; every other ChromeClient effect goes to the host ChromeClient as it
    /// did before.
    pub(super) fn ApplyChromeOutput(&self, effect: EventHandlerChromeEffect) {
        match effect {
            EventHandlerChromeEffect::DidChangeSelectionInSelectControl { document, select } => {
                self.view_client
                    .borrow_mut()
                    .DidChangeSelectionInSelectControl(document, select);
            }
            // No native popup menu, AXObjectCache or script form tool is
            // attached to this embedding, so these notifications have no
            // receiver (the source's null-client branches).
            EventHandlerChromeEffect::UpdatePopupFromElement { .. }
            | EventHandlerChromeEffect::ControlAccessibility { .. }
            | EventHandlerChromeEffect::CancelActiveScriptTool { .. } => {}
            EventHandlerChromeEffect::DidResetFormElement { document, form } => {
                self.view_client.borrow_mut().DidResetFormElement(document, form);
            }
            EventHandlerChromeEffect::DidUpdateCurrentHistoryItem { .. } => {
                self.SaveHistoryState();
            }
            EventHandlerChromeEffect::ShowValidationMessage {
                document,
                anchor,
                message,
                sub_message,
            } => self.ApplyValidationMessageOutput(document, anchor, Some((message, sub_message))),
            EventHandlerChromeEffect::HideValidationMessage { document, anchor } => {
                self.ApplyValidationMessageOutput(document, anchor, None)
            }
            effect => self.view_client.borrow_mut().DidEventHandlerChromeEffect(effect),
        }
    }
}
