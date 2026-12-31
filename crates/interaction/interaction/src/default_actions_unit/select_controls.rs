//! SelectType's frame services (html_select_element.cc, select_type.cc,
//! menu_list_select_type / list_box_select_type) for one Document, over the
//! frame's own doors: the FrameScheduler's user-interaction task runner, the
//! lifecycle and Layout doors of its FrameHost (Document::UpdateStyleAndLayout,
//! LayoutBox::ScrollRectToVisible of the option, the inner element's style
//! outside recalc) and ChromeClient (the locale string, the AXObjectCache
//! gate). The Document's SelectType lifecycle callbacks re-enter the frame's
//! Interaction.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/html/forms/select_type.cc, core/html/forms/html_select_element.cc.
use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use foundation::Persistent;
use interaction_default::default_actions_unit::select_control::SelectControlHost;
use layout_style::style::computed_style::ComputedStyle;

use crate::frame::FrameUnits;
use crate::frame_host::{
    AssertNoFrameViewOpen, FrameClients, FrameHostBinding, FrameTask, FrameTaskType,
    LifecycleTarget,
};
use crate::ownership::InteractionDocument;

// The Document owns both callbacks through its input value sanitizer and
// DefaultActionState. Neither callback may keep that Document alive.
type WeakDocument = Weak<RefCell<dom::DOM>>;

/// The select controls of one Document and the frame that shows them.
pub(crate) struct FrameSelectControls {
    units: Weak<FrameUnits>,
    document: WeakDocument,
    frame: FrameHostBinding,
}

impl FrameSelectControls {
    pub(crate) fn new(
        units: Weak<FrameUnits>,
        document: WeakDocument,
        frame: FrameHostBinding,
    ) -> Rc<Self> {
        Rc::new(Self {
            units,
            document,
            frame,
        })
    }
    /// The frame's outward clients, once bound.
    fn Clients(&self) -> Option<FrameClients> {
        self.units.upgrade()?.frame_clients.borrow().clone()
    }
    /// LocalFrame::GetDocument() is still this Document.
    fn IsActive(&self) -> bool {
        self.document.upgrade().is_some_and(|document| {
            document.try_borrow().is_ok_and(|owner| owner.GetDocument().IsActive())
        })
    }
}

impl SelectControlHost for FrameSelectControls {
    /// GetTaskRunner(TaskType::kUserInteraction)->PostTask (select_type.cc
    /// restore of the selected option).
    fn PostUserInteractionTask(&self, task: Box<dyn FnOnce()>) {
        if !self.IsActive() {
            return;
        }
        let Some(clients) = self.Clients() else {
            return;
        };
        // A frame that left its Page runs no task.
        let _ = clients.scheduler.PostTask(
            self.frame.frame,
            FrameTaskType::UserInteraction,
            FrameTask::Closure(task),
            Duration::ZERO,
        );
    }
    // OptionList::HandlePageUpDown (option_list.cc:183-239) uses the
    // element's synchronous scroll, not ListBoxSelectType's posted task.
    fn ScrollOptionForPageKey(&self, option: u64, alignment: interaction_default::select::OptionScroll) {
        use interaction_default::select::OptionScroll;
        use layout::values::{ScrollIntoViewOptions, ScrollLogicalPosition};
        use layout_style::style::scroll_enums::mojom::blink::ScrollBehavior;
        let _ = self.frame.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        let result = self.frame.MutateLayout(|layout| {
            let mut source = layout.ScrollMut().NativeScrollSource(option)?;
            let block = match alignment {
                OptionScroll::IfNeeded => return Some(source.ScrollIntoViewIfNeeded(false)),
                OptionScroll::Start => ScrollLogicalPosition::Start,
                OptionScroll::End => ScrollLogicalPosition::End,
            };
            Some(source.ScrollIntoViewWithOptions(ScrollIntoViewOptions {
                block,
                inline_position: ScrollLogicalPosition::Nearest,
                behavior: ScrollBehavior::kAuto,
            }))
        });
        if let Some(result) = result.flatten() {
            self.frame.DidScroll(result);
        }
    }

    /// ListBoxSelectType::ScrollToOption (select_type.cc): after
    /// Document::UpdateStyleAndLayout, the list box (or the select itself)
    /// scrolls the option into view; the frame's scroll owner routes the
    /// result.
    fn ScrollOptionIntoView(&self, select: u64, option: u64) {
        let _ = self.frame.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
        let container = {
            let Some(document) = self.document.upgrade() else {
                return;
            };
            let Ok(owner) = document.try_borrow() else {
                return;
            };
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
        let result = (*self.frame.host).MutateLayout(self.frame.frame, |layout| {
            layout.FormControl().ScrollSelectOptionIntoView(container, option)
        });
        if let Some(result) = result {
            AssertNoFrameViewOpen("FrameHost::DidScroll");
            self.frame.host.DidScroll(self.frame.frame, result);
        }
    }
    /// Element::SetNeedsStyleRecalc's out-of-recalc inner style
    /// (MenuListSelectType::UpdateTextStyleAndContent) on the inner
    /// element's LayoutObject, through the frame's Layout door; the frame
    /// then updates.
    fn SetInnerModifiedStyleOutsideStyleRecalc(&self, inner: u64, style: Persistent<ComputedStyle>) {
        if !self.IsActive() {
            return;
        }
        AssertNoFrameViewOpen("FrameHost::ApplyLayout");
        self.frame.host.ApplyLayout(
            self.frame.frame,
            layout::mutation::LayoutMutation::FormControl(
                layout::queries::form_control::FormControlMutation::SetInputModifiedStyleOutsideStyleRecalc {
                    node_id: inner,
                    style,
                },
            ),
        );
        if let Some(clients) = self.Clients() {
            clients.scheduler.ScheduleVisualUpdate(self.frame.frame);
        }
    }
    /// Document::ExistingAXObjectCache() is not null.
    fn HasExistingAXObjectCache(&self) -> bool {
        self.Clients()
            .is_some_and(|clients| clients.chrome.HasExistingAXObjectCache())
    }
    fn TextSettings(&self) -> Option<InteractionTextSettings> {
        self.Clients()?.chrome.InteractionTextSettings()
    }
    /// Locale's "%d selected" string (MenuListSelectType::UpdateTextStyle).
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        self.Clients()
            .expect("live select locale owner")
            .chrome
            .MultipleOptionsSelectedText(count)
    }
}

impl interaction_default::select::ISelectPopupHost for FrameSelectControls {
    /// Document::UpdateStyleAndLayoutForNode(select, kPagePopup)
    /// (MenuListSelectType::ShowPopup, select_type.cc:828-829).
    fn UpdateStyleAndLayoutForPopup(&self) {
        if !self.IsActive() {
            return;
        }
        let _ = self.frame.UpdateLifecycle(LifecycleTarget::StyleAndLayout);
    }
    /// ChromeClient::HasOpenedPopup (select_type.cc:797-798).
    fn HasOpenedPopup(&self) -> bool {
        self.Clients()
            .is_some_and(|clients| clients.chrome.HasOpenedPopup())
    }
    /// ChromeClient::OpenPopupMenu → InternalPopupMenu::Show
    /// (select_type.cc:831-852).
    fn OpenPopupMenu(
        &self,
        request: interaction_hit_testing::frame::PopupMenuRequest,
    ) -> bool {
        if !self.IsActive() {
            return false;
        }
        self.Clients()
            .is_some_and(|clients| clients.chrome.OpenPopupMenu(self.frame.frame, request))
    }
    /// PopupMenu::Hide → ChromeClient::ClosePagePopup (select_type.cc:870-871,
    /// internal_popup_menu.cc:699-718).
    fn ClosePopupMenu(&self, document: u128, select: u64) {
        if let Some(clients) = self.Clients() {
            clients.chrome.ClosePopupMenu(self.frame.frame, document, select);
        }
    }
}

/// SelectType's per-Document lifecycle owner (HTMLSelectElement's
/// list, text-style and parsing callbacks), re-entering the frame's Interaction.
pub(crate) struct FrameSelectControlLifecycle {
    units: Weak<FrameUnits>,
    document: WeakDocument,
}

impl FrameSelectControlLifecycle {
    pub(crate) fn new(units: Weak<FrameUnits>, document: WeakDocument) -> Rc<Self> {
        Rc::new(Self { units, document })
    }
    fn FrameAndDocument(&self) -> Option<(crate::frame::Interaction<'static>, InteractionDocument)> {
        AssertNoFrameViewOpen("Interaction::Apply");
        let document = self.document.upgrade()?;
        let frame = crate::frame::Interaction::ForFrameUnits(self.units.upgrade()?);
        Some((frame, document))
    }
}

impl dom::attribute_lifecycle::SelectControlLifecycle for FrameSelectControlLifecycle {
    fn ListItemsChanged(&self, select: u64, removed_option: Option<u64>) {
        let Some(units) = self.units.upgrade() else {
            return;
        };
        let Some(engine) = units
            .components
            .default_actions
            .as_deref()
            .and_then(|actions| actions.SelectControl())
        else {
            return;
        };
        engine.ListItemsChanged(
            &units.default_actions.default_action_state.select_controls,
            select,
            removed_option,
        );
    }
    /// HTMLSelectElement::UpdateTextStyleAndContent.
    fn TextStyleAndContentChanged(&self, select: u64) {
        if let Some((frame, document)) = self.FrameAndDocument() {
            frame.RefreshSelectTextStyleAndContent(&document, select);
        }
    }
    /// HTMLSelectElement::FinishParsingChildren.
    fn FinishedParsingChildren(&self, select: u64) {
        if let Some((frame, document)) = self.FrameAndDocument() {
            frame.SelectFinishedParsingChildren(&document, select);
        }
    }
}

impl<'a> crate::frame::Interaction<'a> {
    /// Binds the select controls of `document` to this frame (LocalFrame /
    /// LocalFrameView of the Document): SelectType's frame services and the
    /// Document's SelectType lifecycle owner.
    pub fn BindSelectControls(&self, document: &InteractionDocument, frame: FrameHostBinding) {
        let host = FrameSelectControls::new(
            Rc::downgrade(&self.units),
            Rc::downgrade(document),
            frame.clone(),
        );
        let lifecycle = FrameSelectControlLifecycle::new(
            Rc::downgrade(&self.units),
            Rc::downgrade(document),
        );
        self.units.default_actions.default_action_state.select_controls.SetSelectControlHost(
            document,
            host,
            lifecycle,
            frame.frame,
            frame.host,
        );
    }
}
