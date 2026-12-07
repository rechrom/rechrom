//! SelectType's host leaves over the same resident Document/Layout owners,
//! served by the frame's `FrameClient`. Algorithms stay in
//! Interaction/default; Page supplies lifecycle, task runner and
//! ChromeClient/optional AXObjectCache notifications only.
use super::*;
use interaction::embedder::forms::SelectControlHost;

/// Installs the frame's `FrameClient` as the SelectControlHost of its
/// Document's form controls.
pub(super) struct ResidentSelectControlHost;
impl ResidentSelectControlHost {
    /// The main frame's Document.
    pub(super) fn Root(page: &Rc<PageState>, engine: &interaction::Interaction<'static>) {
        Self::Install(
            FrameClient::For(&page.FrameTree().main_frame),
            engine,
            &page.main.Current(),
        );
    }
    /// A child frame's Document, bound while it may still be prepared
    /// (LocalFrame::DidAttachDocument runs before the frame installs it).
    pub(super) fn Child(
        frame: &Rc<local_frame::LocalFrame>,
        runtime: &Rc<FrameDocument>,
        engine: &interaction::Interaction<'static>,
    ) {
        Self::Install(
            FrameClient::ForPreparedDocument(frame, runtime),
            engine,
            runtime,
        );
    }
    pub(super) fn Install(
        client: Rc<FrameClient>,
        engine: &interaction::Interaction<'static>,
        doc: &FrameDocument,
    ) {
        engine
            .FormControlState()
            .SetSelectControlHost(&doc.document.Handle(), client);
    }
}
impl FrameClient {
    /// The frame's Document while it is still the one this client serves.
    fn SelectControlDocument(&self) -> Option<Rc<DocumentEngine>> {
        Some(self.BoundOwners()?.document.document.clone())
    }
    // A child frame's owners resolve only while its runtime is current
    // (`BoundOwners`).
    fn SelectControlEngine(&self) -> Option<interaction::Interaction<'static>> {
        let owners = self.BoundOwners()?;
        let domain = owners.page.FrameTree();
        domain.FocusInteraction(owners.Token())
    }
    /// Document::UpdateStyleAndLayout for this frame.
    fn SelectControlEnsureLayout(&self) {
        if let Some(owners) = self.BoundOwners() {
            owners.EnsureLayoutOutput();
        }
    }
    /// The frame's LayoutEngine for one read, with its Document leased
    /// (ScrollableArea reads its LayoutBox's node, LayoutObject::GetNode).
    fn SelectControlWithLayout<T>(
        &self,
        query: impl FnOnce(&mut layout::LayoutEngine) -> T,
    ) -> Option<T> {
        let owners = self.BoundOwners()?;
        let doc = owners.Doc();
        let _document_lease = super::LeaseLayoutDocument(&doc.document);
        let result = query(&mut doc.layout.borrow_mut());
        Some(result)
    }
}
impl dom::attribute_lifecycle::SelectControlLifecycle for FrameClient {
    fn TextStyleAndContentChanged(&self, select: u64) {
        let (Some(engine), Some(document)) =
            (self.SelectControlEngine(), self.SelectControlDocument())
        else {
            return;
        };
        engine
            .Apply(
                interaction::mutation::InteractionMutation::RefreshSelectTextStyleAndContent(select),
                interaction::mutation::TurnScope::Document(&document.Handle()),
            )
            .unwrap_or_else(|error| panic!("{error}"));
    }
    fn FinishedParsingChildren(&self, select: u64) {
        let (Some(engine), Some(document)) =
            (self.SelectControlEngine(), self.SelectControlDocument())
        else {
            return;
        };
        engine
            .Apply(
                interaction::mutation::InteractionMutation::SelectFinishedParsingChildren(select),
                interaction::mutation::TurnScope::Document(&document.Handle()),
            )
            .unwrap_or_else(|error| panic!("{error}"));
    }
}
impl SelectControlHost for FrameClient {
    fn PostUserInteractionTask(&self, task: Box<dyn FnOnce()>) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        let page = owners.page;
        // Kept: the task is keyed by the main frame's Document, as before.
        let document = page.main.Current().document.borrow().GetDocument().RootHandle();
        page.popup_tasks.Post(
            document,
            0.0,
            super::popup_tasks::PageInteractionTask::FormRestore(Rc::new(RefCell::new(Some(task)))),
        );
    }
    fn ScrollOptionIntoView(&self, select: u64, option: u64) {
        self.SelectControlEnsureLayout();
        let Some(document) = self.SelectControlDocument() else {
            return;
        };
        let container = {
            let owner = document.borrow();
            let document = owner.GetDocument();
            let Some(select) = document.FindNodeById(select) else {
                return;
            };
            let Some(option) = document.FindNodeById(option) else {
                return;
            };
            if !document.IsActive()
                || !document.IsConnectedToDocument(select)
                || document.OptionOwnerSelect(option) != Some(select)
            {
                return;
            }
            document
                .Node(document.SelectListboxElement(select).unwrap_or(select))
                .Id()
        };
        if let Some(result) = self.SelectControlWithLayout(|layout| {
            layout
                .FormControl()
                .ScrollSelectOptionIntoView(container, option)
        }) {
            if let Some(owners) = self.BoundOwners() {
                owners.ApplyNativeScrollResult(result);
            }
        }
    }
    fn HasLayoutObject(&self, node: u64) -> bool {
        self.SelectControlWithLayout(|layout| {
            layout
                .EventRegistry()
                .EventRegistryLayout(Some(node))
                .is_some()
        })
        .unwrap_or(false)
    }
    fn SetInnerModifiedStyleOutsideStyleRecalc(
        &self,
        inner: u64,
        style: foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
    ) {
        let Some(owners) = self.BoundOwners() else {
            return;
        };
        {
            let doc = owners.Doc();
            let owner = doc.document.borrow();
            doc.layout.borrow_mut().Apply(owner.GetDocument(), layout::mutation::LayoutMutation::FormControl(
                layout::queries::form_control::FormControlMutation::SetInputModifiedStyleOutsideStyleRecalc {
                    node_id: inner,
                    style,
                },
            ));
        }
        owners.page.ScheduleVisualUpdate();
    }
    fn HasLayoutBox(&self, node: u64) -> bool {
        self.SelectControlWithLayout(|layout| {
            layout
                .Query().Output()
                .and_then(|output| output.Node(node))
                .is_some_and(|node| node.HitTestFacts().box_)
        })
        .unwrap_or(false)
    }
    // No embedder AXObjectCache is attached: Document::ExistingAXObjectCache()
    // is null.
    fn HasExistingAXObjectCache(&self) -> bool {
        false
    }
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        let page = self.BoundOwners().expect("live select locale owner").page;
        let text = page.client.borrow().MultipleOptionsSelectedText(count);
        text
    }
}

impl PageState {
    /// The embedder side of the OutputUnit (ChromeClientImpl,
    /// LocalFrameClientImpl and the AXObjectCache owner). The default
    /// actions' outputs reach the PageClient's form, popup and accessibility
    /// clients; every other ChromeClient effect goes to the PageClient as it
    /// did before.
    pub(super) fn ApplyChromeOutput(&self, effect: EventHandlerChromeEffect) {
        match effect {
            EventHandlerChromeEffect::DidChangeSelectionInSelectControl { document, select } => {
                self.client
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
                self.client.borrow_mut().DidResetFormElement(document, form);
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
            effect => self.client.borrow_mut().DidEventHandlerChromeEffect(effect),
        }
    }
}
