//! Blink element and document operations during a single popup turn.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! The live Document owns the stacks and state. No borrow of a DOM node
//! survives an event callback or a layout update.

use crate::{
    CloseWatcherInput, DialogEvent, DialogInput, ICloseWatcherEngine, IDialogEngine, IDialogHost,
    PointerDomError, PopupContext,
};
use crate::{
    IInterestEngine, IInterestHost, IMenuTriangleEngine, IMenuTriangleHost, IPopoverEngine,
    IPopoverHost, InterestAction, InterestChange, InterestInput, MenuTriangleEvent,
    MenuTriangleInput, PopoverEvent, PopoverInput,
};

/// One synchronous turn borrows the installed policies and live document.
pub(super) struct PopupTurn<'a> {
    pub(super) frame: &'a PopupContext<'a>,
    pub(super) watchers: &'a dyn ICloseWatcherEngine<PointerDomError>,
    pub(super) dialogs: &'a dyn IDialogEngine,
    pub(super) details: &'a dyn crate::IDetailsToggleEngine,
    pub(super) popovers: &'a dyn IPopoverEngine,
    pub(super) interest: &'a dyn IInterestEngine,
    pub(super) triangle: &'a dyn IMenuTriangleEngine,
}

impl PopupTurn<'_> {
    fn InterestInput(&self) -> InterestInput<'_> {
        InterestInput {
            frame: self.frame,
            host: self,
        }
    }
    pub(super) fn HandleInterest(&self, action: InterestAction<'_>) -> Result<(), PointerDomError> {
        self.interest.Handle(&self.InterestInput(), action)
    }
    fn TriangleInput(&self) -> MenuTriangleInput<'_> {
        MenuTriangleInput {
            frame: self.frame,
            host: self,
        }
    }
    pub(super) fn HandleTriangle(&self, event: MenuTriangleEvent) -> Result<(), PointerDomError> {
        self.triangle.Handle(&self.TriangleInput(), event)
    }
    pub(super) fn DialogInput(&self) -> DialogInput<'_> {
        DialogInput {
            frame: self.frame,
            watchers: self.watchers,
            watcher_input: self.WatcherInput(),
            host: self,
        }
    }
    pub(super) fn HandleDialog(&self, event: DialogEvent<'_>) -> Result<(), PointerDomError> {
        self.dialogs.Handle(&self.DialogInput(), event)
    }

    pub(super) fn HandlePopover(&self, event: PopoverEvent<'_>) -> Result<(), PointerDomError> {
        self.popovers.Handle(
            &PopoverInput {
                frame: self.frame,
                watchers: self.watchers,
                watcher_input: self.WatcherInput(),
                host: self,
            },
            event,
        )
    }
    pub(super) fn WatcherInput(&self) -> CloseWatcherInput<'_, PointerDomError> {
        CloseWatcherInput {
            document: self.frame.document,
            targets: self.frame.event_targets,
            history_activation: self.frame.history_activation,
            events: self,
        }
    }
}

impl IDialogHost for PopupTurn<'_> {
    fn HidePopoversForDialog(&self, node: u64) -> Result<(), PointerDomError> {
        self.HandlePopover(PopoverEvent::DialogOpening(node))
    }
}

impl IPopoverHost for PopupTurn<'_> {
    fn FocusDialog(&self, node: u64) {
        self.dialogs.FocusForPopover(&self.DialogInput(), node);
    }
    fn InterestForElement(&self, node: u64) -> Option<u64> {
        self.interest
            .InterestForElement(&self.InterestInput(), node)
    }
    fn SuppressNextFocus(&self, invoker: u64, target: u64) {
        self.interest
            .SuppressNextFocus(&self.InterestInput(), invoker, target)
    }
    fn LoseInterestWithoutClosing(&self, node: u64) -> Result<(), PointerDomError> {
        self.HandleInterest(InterestAction::PopoverHiding(node))
    }
    fn MaybeCreateMenuTriangle(
        &self,
        node: u64,
        invoker: Option<u64>,
    ) -> Result<(), PointerDomError> {
        self.HandleTriangle(MenuTriangleEvent::PopoverShown { node, invoker })
    }
    fn RecheckMenuTriangle(&self) -> Result<(), PointerDomError> {
        self.HandleTriangle(MenuTriangleEvent::Recheck)
    }
}

impl IInterestHost for PopupTurn<'_> {
    fn ShouldDefer(&self, change: InterestChange) -> Result<bool, PointerDomError> {
        self.triangle.ShouldDefer(&self.TriangleInput(), change)
    }
    fn ShowForInterest(&self, node: u64, invoker: u64) -> Result<(), PointerDomError> {
        self.HandlePopover(PopoverEvent::InterestGained { node, invoker })
    }
    fn HideForInterest(&self, node: u64, invoker: u64) -> Result<(), PointerDomError> {
        self.HandlePopover(PopoverEvent::InterestLost { node, invoker })
    }
}
impl IMenuTriangleHost for PopupTurn<'_> {
    fn IsTopmostMenu(&self, submenu: u64) -> bool {
        self.popovers.IsTopmostMenu(self.frame, submenu)
    }
    fn IsInMenuChain(&self, submenu: u64, target: u64) -> bool {
        self.popovers.IsInMenuChain(self.frame, submenu, target)
    }
    fn Replay(&self, change: InterestChange) -> Result<(), PointerDomError> {
        self.HandleInterest(InterestAction::Replay(change))
    }
}
