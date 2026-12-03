//! SelectType's host leaves over the same resident Document/Layout owners.
//! Algorithms stay in Interaction/default; Page supplies lifecycle, task runner
//! and ChromeClient/optional AXObjectCache notifications only.
use super::local_frame_scroll::InteractionScrollOwner;
use super::*;
use interaction::embedder::forms::SelectControlHost;

pub(super) struct ResidentSelectControlHost(InteractionScrollOwner);
impl ResidentSelectControlHost {
    pub(super) fn Root(page: &Rc<PageState>, engine: &interaction::Interaction<'static>) {
        Self::Install(
            InteractionScrollOwner::Root(Rc::downgrade(page)),
            engine,
            &page.document.Handle(),
        );
    }
    pub(super) fn Child(
        frame: &Rc<local_frame::LocalFrame>,
        runtime: &Rc<local_frame::LocalFrameRuntime>,
        engine: &interaction::Interaction<'static>,
    ) {
        Self::Install(
            InteractionScrollOwner::Child {
                frame: Rc::downgrade(frame),
                runtime: Rc::downgrade(runtime),
            },
            engine,
            &runtime.document.Handle(),
        );
    }
    fn Install(
        owner: InteractionScrollOwner,
        engine: &interaction::Interaction<'static>,
        document: &interaction::mutation::InteractionDocument,
    ) {
        let host = Rc::new(Self(owner));
        engine
            .FormControlState()
            .SetSelectControlHost(document, host);
    }
    fn Document(&self) -> Option<Rc<DocumentEngine>> {
        match &self.0 {
            InteractionScrollOwner::Root(page) => Some(page.upgrade()?.document.clone()),
            InteractionScrollOwner::Child { .. } => Some(self.0.ChildOwners()?.1.document.clone()),
        }
    }
    fn Engine(&self) -> Option<interaction::Interaction<'static>> {
        let page = self.0.Page()?;
        let domain = page.local_frames.get()?;
        domain.FocusInteraction(match &self.0 {
            InteractionScrollOwner::Root(_) => domain.root,
            InteractionScrollOwner::Child { .. } => self.0.ChildOwners()?.0.state.Identity(),
        })
    }
    fn EnsureLayout(&self) {
        match &self.0 {
            InteractionScrollOwner::Root(page) => {
                if let Some(page) = page.upgrade() {
                    page.EnsureLayoutOutput();
                }
            }
            InteractionScrollOwner::Child { .. } => {
                if let Some((frame, runtime)) = self.0.ChildOwners() {
                    frame.EnsureFocusLayout(&runtime);
                }
            }
        }
    }
    fn ApplyScroll(&self, result: layout::scroll::NativeScrollResult) {
        match &self.0 {
            InteractionScrollOwner::Root(page) => {
                if let Some(page) = page.upgrade() {
                    page.ApplyNativeScrollResult(result);
                }
            }
            InteractionScrollOwner::Child { .. } => {
                if let Some((frame, runtime)) = self.0.ChildOwners() {
                    frame.ApplyNativeScrollResult(&runtime, result);
                }
            }
        }
    }
}
impl dom::attribute_lifecycle::SelectControlLifecycle for ResidentSelectControlHost {
    fn TextStyleAndContentChanged(&self, select: u64) {
        let (Some(engine), Some(document)) = (self.Engine(), self.Document()) else {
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
        let (Some(engine), Some(document)) = (self.Engine(), self.Document()) else {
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
impl SelectControlHost for ResidentSelectControlHost {
    fn PostUserInteractionTask(&self, task: Box<dyn FnOnce()>) {
        let Some(page) = self.0.Page() else {
            return;
        };
        let document = page.document.borrow().GetDocument().RootHandle();
        page.popup_tasks.Post(
            document,
            0.0,
            super::popup_tasks::PageInteractionTask::FormRestore(Rc::new(RefCell::new(Some(task)))),
        );
    }
    fn ScrollOptionIntoView(&self, select: u64, option: u64) {
        self.EnsureLayout();
        let Some(document) = self.Document() else {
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
        if let Some(result) = self
            .0
            .WithLayout(|layout| {
                layout
                    .FormControl()
                    .ScrollSelectOptionIntoView(container, option)
            })
        {
            self.ApplyScroll(result);
        }
    }
    fn HasLayoutObject(&self, node: u64) -> bool {
        self.0
            .WithLayout(|layout| {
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
        self.0
            .WithLayout(|layout| {
                layout.ApplyMutation(layout::mutation::LayoutMutation::FormControl(
                    layout::views::form_control::FormControlMutation::SetInputModifiedStyleOutsideStyleRecalc {
                        node_id: inner,
                        style,
                    },
                ))
            });
        if let Some(page) = self.0.Page() {
            page.dirty.set(true);
            page.scroll_only.set(false);
        }
    }
    fn HasLayoutBox(&self, node: u64) -> bool {
        self.0
            .WithLayout(|layout| {
                layout
                    .Output()
                    .and_then(|output| output.Node(node))
                    .is_some_and(|node| node.HitTestFacts().box_)
            })
            .unwrap_or(false)
    }
    fn HasExistingAXObjectCache(&self) -> bool {
        self.0
            .Page()
            .is_some_and(|page| page.client.borrow().SelectAccessibilityClient().is_some())
    }
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        let page = self.0.Page().expect("live select locale owner");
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
            EventHandlerChromeEffect::UpdatePopupFromElement { document, select } => {
                let client = self.client.borrow().NativeSelectPopupClient();
                if let Some(client) = client {
                    client.UpdateFromElement(document, select);
                }
            }
            EventHandlerChromeEffect::ControlAccessibility {
                document,
                notification,
            } => {
                let client = self.client.borrow().SelectAccessibilityClient();
                if let Some(client) = client {
                    client.Notify(document, notification);
                }
            }
            EventHandlerChromeEffect::CancelActiveScriptTool { document, form } => {
                let client = self.client.borrow().FormToolClient();
                if let Some(client) = client {
                    client.CancelActiveScriptTool(document, form);
                }
            }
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
