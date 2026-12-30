//! The DefaultActionsUnit's popup lifecycle (`crates/interaction/README.md`,
//! rows C6b and D2 (f)): the concrete DOM side of Blink's popover
//! (html_element.cc ShowPopoverInternal / HidePopoverInternal and light
//! dismiss), HTMLDialogElement (show/showModal/close/requestClose, focus
//! steps), CloseWatcher and its WatcherStack (close_watcher.cc),
//! HTMLDetailsElement's pending toggle task (html_details_element.cc),
//! interestfor (element.cc), the menu safe triangle, and LocalFrame's
//! history user activation (local_frame.cc SetHadUserInteraction).
//!
//! The translated algorithms live at their Blink paths in `core::html` /
//! `core::dom` and take this concrete `PopupLifecycle`: its members are the
//! HTMLElement, HTMLDialogElement, CloseWatcher, Element interest, menu safe
//! triangle and Document calls those algorithms make, run over the frame's
//! live DOM owner. The popover / dialog / watcher / interest state stays where DOM keeps it
//! (`dom::Document::PopupLifecycleState`, Blink's Document and
//! ElementRareData members); the frame's history activation is the
//! DefaultActionsUnit's `FrameDefaultActions::history_activation`. Event
//! dispatch, the turn's focus events and the frame's embedder leaves go
//! through the dispatcher's `DefaultActionsHost`; toggle / close / interest
//! tasks are Blink's own posted tasks (`PopupTaskRunner::PostTask`, on the
//! frame's FrameScheduler), nothing else is queued.
use super::{FrameDefaultActions, InputTypeContext, InteractionDocument};
use crate::core::html::closewatcher::close_watcher::{
    AllowCancel, CloseWatcher, NativeCloseWatcher, WatcherStack, WatcherState,
};
use crate::core::{
    dom::element_interest,
    html::dialog_lifecycle,
    html::menu_safe_triangle::{self, TriangleFacts},
    html::pointer_light_dismiss,
    html::popover_lifecycle,
};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
use dom_values::popup_types::*;
use interaction_event_dispatch::core::dom::events::event::{EventInterface, EventRef, EventTargetRef};
use interaction_event_dispatch::core::dom::events::event_init::EventInit;
use interaction_event_dispatch::core::events::interest_event::InterestEvent;
use interaction_event_dispatch::core::events::pointer_event::PointerEventRef;
use interaction_event_dispatch::core::events::toggle_event::ToggleEvent;
use interaction_focus::core::dom::document_focus::DocumentFocus;
use interaction_focus::core::dom::element_mouse_focus::DocumentFocusDelegates;
use interaction_focus::core::dom::focus_delegate;
use interaction_focus::core::page::focus_navigation_owner::PageFocusNavigation;
use interaction_input::public::common::frame::history_user_activation_state::HistoryUserActivationState;
use interaction_input::public::common::input::web_mouse_event::WebMouseEvent;
use interaction_hit_testing::frame::{
    FrameHost, FrameScheduler, FrameTaskHandle, FrameTaskType, FrameView, InteractionFrameId,
    LifecycleTarget,
};
use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

#[derive(Clone, Debug)]
pub enum PointerDomError {
    MissingLifecycleService,
    MissingDialogGeometry(u64),
    Lifecycle(String),
}
impl std::fmt::Display for PointerDomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PointerDomError {}

/// The source posts weak invoker/target tasks; the document task owner supplies
/// cancellation and retains the document identity rather than a scoped borrow.
#[derive(Clone, Copy, Debug)]
pub enum PopupTask {
    InterestGained {
        invoker: u64,
        target: u64,
    },
    InterestLost {
        invoker: u64,
        target: u64,
    },
    Toggle {
        node: u64,
        old_open: bool,
        new_open: bool,
        source: Option<u64>,
        dialog: bool,
    },
    DialogClose {
        node: u64,
    },
    /// HTMLDetailsElement::DispatchPendingEvent (html_details_element.cc:58-70).
    DetailsToggle {
        node: u64,
        by_parser: bool,
    },
    MenuTriangleExpire {
        triangle: MenuTriangleId,
    },
    /// SpinButtonElement::RepeatingTimerFired (spin_button_element.cc:
    /// 219-221): one firing of the spin button's repeating_timer_, a
    /// HeapTaskRunnerTimer on the Document's kInternalDefault task runner
    /// (spin_button_element.cc:54-56).
    SpinButtonRepeatingTimer {
        spin: u64,
    },
}
/// Element's kMiscPlatformAPI task runner (element.cc:12910-12977: the
/// toggle / close / interest tasks Blink posts with
/// PostCancellableDelayedTask) on the frame's FrameScheduler. The scheduler
/// holds only the handle; the task body stays here under it and comes back
/// through `InteractionMutation::RunTask(handle)` ([`TakePopupTask`]).
pub struct PopupTaskRunner {
    frame: InteractionFrameId,
    scheduler: Rc<dyn FrameScheduler>,
    tasks: RefCell<HashMap<FrameTaskHandle, PopupTask>>,
}
impl PopupTaskRunner {
    /// GetTaskRunner(TaskType::kMiscPlatformAPI)->PostCancellableDelayedTask
    /// (element.cc:12910-12977). A frame that left its Page posts nothing:
    /// the returned id runs no task.
    pub fn PostTask(&self, delay_seconds: f64, task: PopupTask) -> PopupTaskId {
        let delay = Duration::try_from_secs_f64(delay_seconds.max(0.0)).unwrap_or(Duration::MAX);
        self.PostDelayedTask(FrameTaskType::UserInteraction, delay, task)
    }
    /// Document::GetTaskRunner(task_type)->PostDelayedTask for a UA
    /// element's own timer (SpinButtonElement's repeating_timer_ runs on
    /// kInternalDefault, spin_button_element.cc:54-56).
    pub fn PostDelayedTask(
        &self,
        task_type: FrameTaskType,
        delay: Duration,
        task: PopupTask,
    ) -> PopupTaskId {
        match self.scheduler.PostDelayedTask(self.frame, task_type, delay) {
            Ok(handle) => {
                self.tasks.borrow_mut().insert(handle, task);
                PopupTaskId(handle.0)
            }
            Err(_) => PopupTaskId(0),
        }
    }
    /// TaskHandle::Cancel.
    pub fn CancelTask(&self, task: PopupTaskId) {
        let handle = FrameTaskHandle(task.0);
        if self.tasks.borrow_mut().remove(&handle).is_some() {
            self.scheduler.CancelTask(self.frame, handle);
        }
    }
    /// The body of the due task `handle`, once; None when it was cancelled,
    /// already ran or is not a popup task.
    pub fn Take(&self, handle: FrameTaskHandle) -> Option<PopupTask> {
        self.tasks.borrow_mut().remove(&handle)
    }
}
/// The Document's popup services: its task runner and its frame (the frame
/// tree's FrameHost the layout reads go through).
pub struct PopupLifecycleServicesHandle {
    services: Rc<PopupTaskRunner>,
    frame: InteractionFrameId,
    host: Rc<dyn FrameHost>,
}
/// LocalFrame::DidAttachDocument for the Document's popover / dialog
/// services: the frame's task runner and its frame tree's FrameHost. Every
/// frame's Document installs them once (`InteractionEngine::Attach`).
pub fn InstallPopupLifecycleServices(
    document: &InteractionDocument,
    frame: InteractionFrameId,
    host: Rc<dyn FrameHost>,
    scheduler: Rc<dyn FrameScheduler>,
) {
    let mut owner = document.borrow_mut();
    let state = owner.GetDocumentMut().PopupLifecycleStateMut();
    if state.pointer_dom_services.is_some() {
        return;
    }
    state.pointer_dom_services = Some(Rc::new(PopupLifecycleServicesHandle {
        services: Rc::new(PopupTaskRunner {
            frame,
            scheduler,
            tasks: RefCell::new(HashMap::new()),
        }),
        frame,
        host,
    }));
}
/// The task runner `document`'s frame installed
/// (`InstallPopupLifecycleServices`), None before it is attached.
pub(crate) fn DocumentTaskRunner(document: &InteractionDocument) -> Option<Rc<PopupTaskRunner>> {
    let services = document
        .borrow()
        .GetDocument()
        .PopupLifecycleState()
        .pointer_dom_services
        .clone()?;
    let services = services.downcast::<PopupLifecycleServicesHandle>().ok()?;
    Some(services.services.clone())
}
/// The popover / dialog task `document`'s task runner posted under
/// `handle`, once (`InteractionMutation::RunTask`).
pub fn TakePopupTask(document: &InteractionDocument, handle: FrameTaskHandle) -> Option<PopupTask> {
    let services = document
        .borrow()
        .GetDocument()
        .PopupLifecycleState()
        .pointer_dom_services
        .clone()?;
    let services = services.downcast::<PopupLifecycleServicesHandle>().ok()?;
    services.services.Take(handle)
}

/// One turn's view of the frame's popup lifecycle: the DefaultActionsUnit
/// borrow (`InputTypeContext`: live DOM owner, emitter, clock, targets and
/// the dispatcher as host), the frame's history activation, and the
/// FocusUnit's Document focus owner and focus navigation. Never kept past
/// the turn.
pub struct PopupLifecycle<'a> {
    context: InputTypeContext<'a>,
    history_activation: Rc<RefCell<HistoryUserActivationState>>,
    focus: Option<Rc<DocumentFocus>>,
    navigation: Option<Rc<PageFocusNavigation>>,
}

impl<'a> PopupLifecycle<'a> {
    pub fn new(
        context: InputTypeContext<'a>,
        frame: &FrameDefaultActions,
        focus: Option<Rc<DocumentFocus>>,
        navigation: Option<Rc<PageFocusNavigation>>,
    ) -> Self {
        Self {
            context,
            history_activation: frame.history_activation.clone(),
            focus,
            navigation,
        }
    }
}

/// LocalFrame's history user activation and the WatcherStack / CloseWatcher
/// members close_watcher.cc calls (formerly `HistoryUserActivation` and
/// `CloseWatcherEnvironment`).
impl PopupLifecycle<'_> {
    pub(crate) fn IsHistoryUserActivationActive(&self) -> bool {
        self.history_activation.borrow().IsActive()
    }
    // LocalFrame::ConsumeHistoryUserActivation: the browser side consumes
    // it for every frame of the page.
    pub(crate) fn ConsumeHistoryUserActivation(&self) {
        self.context.host.ConsumeHistoryUserActivation();
    }
    pub(crate) fn ReadGroups<T>(&self, read: impl FnOnce(&[Vec<CloseWatcherId>]) -> T) -> T {
        self.Read(|d| read(&d.PopupLifecycleState().close_watcher_stack.watcher_groups))
    }
    pub(crate) fn WriteGroups<T>(&self, write: impl FnOnce(&mut Vec<Vec<CloseWatcherId>>) -> T) -> T {
        self.Write(|d| {
            write(
                &mut d
                    .PopupLifecycleStateMut()
                    .close_watcher_stack
                    .watcher_groups,
            )
        })
    }
    pub(crate) fn AllowedGroups(&self) -> usize {
        self.Read(|d| d.PopupLifecycleState().close_watcher_stack.allowed_groups)
    }
    pub(crate) fn SetAllowedGroups(&self, count: usize) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watcher_stack
                .allowed_groups = count
        });
    }
    pub(crate) fn NextUserInteractionCreatesANewAllowedGroup(&self) -> bool {
        self.Read(|d| {
            d.PopupLifecycleState()
                .close_watcher_stack
                .next_user_interaction_creates_a_new_allowed_group
        })
    }
    pub(crate) fn SetNextUserInteractionCreatesANewAllowedGroup(&self, value: bool) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watcher_stack
                .next_user_interaction_creates_a_new_allowed_group = value
        });
    }
    pub(crate) fn CloseWatcherState(&self, watcher: CloseWatcherId) -> WatcherState {
        self.Read(|d| {
            let w = d
                .PopupLifecycleState()
                .close_watchers
                .get(&watcher)
                .expect("canonical CloseWatcher identity");
            WatcherState {
                closed: w.closed,
                enabled: w.enabled,
                dispatching_cancel: w.dispatching_cancel,
            }
        })
    }
    pub(crate) fn SetDispatchingCancel(&self, watcher: CloseWatcherId, value: bool) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watchers
                .get_mut(&watcher)
                .expect("canonical CloseWatcher identity")
                .dispatching_cancel = value
        });
    }
    pub(crate) fn SetEnabledState(&self, watcher: CloseWatcherId, enabled: bool) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watchers
                .get_mut(&watcher)
                .expect("canonical watcher")
                .enabled = enabled
        });
    }
    pub(crate) fn BindCloseListener(&self) {
        self.Write(|d| {
            let stack = &mut d.PopupLifecycleStateMut().close_watcher_stack;
            stack.close_listener = Some(
                stack
                    .close_signal_host
                    .clone()
                    .expect("LocalFrame close-signal host is bound"),
            );
        });
    }
    pub(crate) fn ResetCloseListener(&self) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .close_watcher_stack
                .close_listener = None
        });
    }
    pub(crate) fn SetClosedAndClearAbortAlgorithm(&self, watcher: CloseWatcherId) {
        let owner = self.Write(|d| {
            let w = d
                .PopupLifecycleStateMut()
                .close_watchers
                .get_mut(&watcher)
                .expect("canonical CloseWatcher identity");
            w.closed = true;
            w.abort_algorithm = None;
            w.script_owner.clone()
        });
        if let Some(owner) = owner {
            let owner = owner
                .downcast::<NativeCloseWatcher>()
                .expect("CloseWatcher native owner");
            owner.abort_handle.borrow_mut().take();
            let notify = owner.did_destroy.borrow_mut().take();
            if let Some(notify) = notify {
                notify();
            }
        }
    }
    pub(crate) fn HasWindow(&self) -> bool {
        self.context.event_targets.WindowDocument().IsAttached()
    }
    pub(crate) fn IsDocumentActive(&self) -> bool {
        self.Read(|d| d.IsActive())
    }
    // HTMLDialogElement::CloseWatcherFiredCancel and the native popover
    // listener. Only the dialog listener forwards cancel to its DOM element.
    pub(crate) fn DispatchCancel(
        &self,
        watcher: CloseWatcherId,
        cancelable: bool,
    ) -> Result<bool, PointerDomError> {
        let owner = self.Read(|d| d.PopupLifecycleState().close_watchers[&watcher].owner);
        match owner {
            CloseWatcherOwner::Dialog(node) => {
                let mut event =
                    interaction_event_dispatch::core::dom::events::event::Event::CreateWithInitializer(
                        "cancel",
                        &EventInit {
                            cancelable,
                            ..Default::default()
                        },
                        self.context.clock.as_ref(),
                    );
                event.SetTrusted(true);
                let event = EventRef::new(event);
                self.context.host.DispatchEvent(node, event.clone());
                let prevented = event.borrow().BaseEvent().defaultPrevented();
                event.borrow_mut().BaseEventMut().SetDefaultHandled();
                Ok(prevented)
            }
            CloseWatcherOwner::Popover(_) => Ok(false),
            CloseWatcherOwner::Script => {
                let target = self.ScriptWatcher(watcher)?;
                let mut event =
                    interaction_event_dispatch::core::dom::events::event::Event::CreateWithInitializer(
                        "cancel",
                        &EventInit {
                            cancelable,
                            ..Default::default()
                        },
                        self.context.clock.as_ref(),
                    );
                event.SetTrusted(true);
                let event = EventRef::new(event);
                self.context.host.DispatchCloseWatcherEvent(&target, event.clone());
                let prevented = event.borrow().BaseEvent().defaultPrevented();
                Ok(prevented)
            }
        }
    }
    // Native close listeners reenter the existing lifecycle, sharing the same
    // watcher, top-layer, focus restoration, task and mutation owners.
    pub(crate) fn DispatchClose(&self, watcher: CloseWatcherId) -> Result<(), PointerDomError> {
        let owner = self.Read(|d| d.PopupLifecycleState().close_watchers[&watcher].owner);
        match owner {
            CloseWatcherOwner::Dialog(node) => {
                let (value, source) = self.Read(|d| {
                    let data = d
                        .PopupLifecycleState()
                        .dialogs
                        .get(&node)
                        .expect("CloseWatcher dialog owner");
                    (
                        data.request_close_return_value.clone(),
                        data.request_close_source_element,
                    )
                });
                dialog_lifecycle::Close(self, node, value.as_deref(), source, false)?;
                self.Write(|d| {
                    if let Some(dialog) = d.PopupLifecycleStateMut().dialogs.get_mut(&node) {
                        dialog.request_close_source_element = None;
                    }
                });
                Ok(())
            }
            CloseWatcherOwner::Popover(node) => {
                popover_lifecycle::HidePopoverInternal(
                    self,
                    node,
                    None,
                    HidePopoverFocusBehavior::FocusPreviousElement,
                    HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
                )?;
                Ok(())
            }
            CloseWatcherOwner::Script => {
                let target = self.ScriptWatcher(watcher)?;
                let mut event =
                    interaction_event_dispatch::core::dom::events::event::Event::CreateWithInitializer(
                        "close",
                        &EventInit::default(),
                        self.context.clock.as_ref(),
                    );
                event.SetTrusted(true);
                self.context.host.DispatchCloseWatcherEvent(&target, EventRef::new(event));
                Ok(())
            }
        }
    }
}

impl PopupLifecycle<'_> {
    // LocalFrame::SetHadUserInteraction: history activation and stack allowance
    // advance together, independently from transient activation consumption.
    pub fn SetHadUserInteraction(&self, value: bool) {
        let now = self.context.clock.Now();
        self.RecordHadUserInteraction(value, now);
        if value {
            self.context.host.NotifyHistoryUserActivation(now);
        }
    }
    pub fn RecordHadUserInteraction(
        &self,
        value: bool,
        now: interaction_input::base::time::time::TimeTicks,
    ) {
        if value {
            self.history_activation.borrow_mut().Activate(now);
        } else {
            self.history_activation.borrow_mut().Clear();
        }
        WatcherStack::SetHadUserInteraction(self, value);
    }
    pub fn CloseWatcherEscapeKeyHandler(
        &self,
        event: &interaction_event_dispatch::core::events::keyboard_event::KeyboardEventRef,
    ) -> Result<(), PointerDomError> {
        WatcherStack::EscapeKeyHandler(self, event)
    }
    pub fn CreateScriptCloseWatcher(
        &self,
        host_id: u64,
        target: Rc<interaction_event_dispatch::core::dom::events::event_target::EventTarget>,
        aborted: bool,
    ) -> Result<Rc<NativeCloseWatcher>, PointerDomError> {
        let e = self;
        if !e.HasWindow() || !e.IsDocumentActive() {
            return Err(PointerDomError::Lifecycle(
                "CloseWatchers cannot be created in detached Windows".into(),
            ));
        }
        let watcher = e.Write(|d| {
            d.PopupLifecycleStateMut()
                .CreateCloseWatcher(CloseWatcherOwner::Script)
        });
        let native = Rc::new(NativeCloseWatcher {
            watcher,
            host_id,
            target,
            abort_handle: RefCell::new(None),
            did_destroy: RefCell::new(None),
        });
        e.Write(|d| {
            let watcher = d
                .PopupLifecycleStateMut()
                .close_watchers
                .get_mut(&watcher)
                .unwrap();
            watcher.closed = aborted;
            watcher.script_owner = Some(native.clone());
        });
        if !aborted {
            WatcherStack::Add(e, watcher);
        }
        Ok(native)
    }
    pub fn InvokeScriptCloseWatcher(
        &self,
        watcher: CloseWatcherId,
        request: bool,
    ) -> Result<(), PointerDomError> {
        if request {
            CloseWatcher::RequestClose(self, watcher, AllowCancel::kAlways)?;
        } else {
            CloseWatcher::close(self, watcher)?;
        }
        Ok(())
    }
    pub fn DestroyScriptCloseWatcher(&self, watcher: CloseWatcherId) {
        CloseWatcher::destroy(self, watcher);
    }
    pub fn SignalCloseWatchers(&self) -> Result<(), PointerDomError> {
        if WatcherStack::AnyEnabledWatchers(self) {
            WatcherStack::Signal(self)?;
        }
        Ok(())
    }
}
impl PopupLifecycle<'_> {
    fn ScriptWatcher(
        &self,
        watcher: CloseWatcherId,
    ) -> Result<Rc<NativeCloseWatcher>, PointerDomError> {
        self.Read(|d| {
            d.PopupLifecycleState().close_watchers[&watcher]
                .script_owner
                .clone()
        })
        .and_then(|owner| owner.downcast().ok())
        .ok_or_else(|| {
            PointerDomError::Lifecycle("CloseWatcher native EventTarget owner is absent".into())
        })
    }
    fn EnsureOpenDialog(&self, node: u64) {
        if !PopupLifecycle::IsOpenAndActiveDialog(self, node) {
            return;
        }
        self.Write(|d| {
            let s = d.PopupLifecycleStateMut();
            if !s.all_open_dialogs.contains(&node) {
                s.all_open_dialogs.push(node);
            }
            let existing = s.dialogs.entry(node).or_default().close_watcher;
            if existing.is_none() {
                let watcher = s.CreateCloseWatcher(CloseWatcherOwner::Dialog(node));
                s.dialogs.get_mut(&node).unwrap().close_watcher = Some(watcher);
                return Some(watcher);
            }
            None
        })
        .inspect(|&watcher| {
            WatcherStack::Add(self, watcher);
        });
        PopupLifecycle::SetCloseWatcherEnabledState(self, node);
    }
    // HTMLDialogElement::SetFocusForDialog (html_dialog_element.cc).
    pub(crate) fn SetFocusForDialog(&self, node: u64) {
        let Some(focus) = &self.focus else { return };
        focus.lifecycle.UpdateStyleAndLayoutTreeForElement(node);
        if foundation::RuntimeEnabledFeatures::DialogNewFocusBehaviorEnabled() {
            self.SetFocusForDialogNewBehavior(node);
        } else {
            self.SetFocusForDialogLegacy(node);
        }
    }
    fn Toggle(
        &self,
        node: u64,
        kind: &str,
        old_open: bool,
        new_open: bool,
        source: Option<u64>,
        cancelable: bool,
    ) -> bool {
        let source = source.and_then(|source| self.context.event_targets.ResolveTarget(source));
        let references = foundation::RuntimeEnabledFeatures::ShadowRootReferenceTargetEnabled();
        let mut event = ToggleEvent::WithInitializer(
            kind,
            &EventInit {
                cancelable,
                composed: source.is_some() && references,
                ..Default::default()
            },
            if old_open { "open" } else { "closed" },
            if new_open { "open" } else { "closed" },
            source,
            references,
            self.context.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        let event = EventRef::new(event);
        self.context.host.DispatchEvent(node, event.clone());
        let allowed = !event.borrow().BaseEvent().defaultPrevented();
        allowed
    }
    fn Focus(&self, node: u64, prevent_scroll: bool) {
        self.FocusWithSelection(
            node,
            interaction_focus::core::dom::element::SelectionBehaviorOnFocus::kRestore,
            prevent_scroll,
        );
    }
    fn FocusWithSelection(
        &self,
        node: u64,
        selection_behavior: interaction_focus::core::dom::element::SelectionBehaviorOnFocus,
        prevent_scroll: bool,
    ) {
        use interaction_focus::{
            core::dom::focus_params::FocusParams, public::mojom::input::focus_type::FocusType,
        };
        let mut params = FocusParams::default();
        params.r#type = FocusType::kScript;
        params.selection_behavior = selection_behavior;
        if prevent_scroll {
            let options = dom_values::FocusOptions {
                prevent_scroll: true,
                ..Default::default()
            };
            params.options = Rc::new(options);
        }
        // Element::Focus(params) on the Document's focus owner, with this
        // turn's dispatcher as the focus event dispatch.
        self.context.host.FocusWithParams(node, &params);
    }
    fn DestroyWatcher(&self, id: CloseWatcherId) {
        CloseWatcher::destroy(self, id);
    }
    // Source html_dialog_element.cc:225-238 and close_watcher.cc:242-281.
    pub fn RequestDialogClose(&self, node: u64) -> Result<(), PointerDomError> {
        dialog_lifecycle::RequestCloseInternal(self, node, Some(&[]), None)
    }
    pub(crate) fn CloseWatcherRequestCloseAlways(&self, node: u64) -> Result<(), PointerDomError> {
        if !PopupLifecycle::IsOpenAndActiveDialog(self, node) {
            return Ok(());
        }
        let watcher = self
            .Read(|d| {
                d.PopupLifecycleState()
                    .dialogs
                    .get(&node)
                    .and_then(|data| data.close_watcher)
            })
            .ok_or_else(|| {
                PointerDomError::Lifecycle("open dialog requires its CloseWatcher owner".into())
            })?;
        CloseWatcher::RequestClose(self, watcher, AllowCancel::kAlways)?;
        Ok(())
    }
    fn Read<T>(&self, read: impl FnOnce(&dom::Document) -> T) -> T {
        let owner = self.context.document.borrow();
        read(owner.GetDocument())
    }
    /// The Document's focus-delegate reads (the Document-backed
    /// FocusDelegateTree with the frame's FocusController).
    fn FocusDelegates(&self) -> Option<DocumentFocusDelegates<'_>> {
        Some(self.focus.as_ref()?.FocusDelegates(self.navigation.as_deref()))
    }
    fn Write<T>(&self, write: impl FnOnce(&mut dom::Document) -> T) -> T {
        let mut owner = self.context.document.borrow_mut();
        write(owner.GetDocumentMut())
    }
    fn Handle(&self) -> Result<Rc<PopupLifecycleServicesHandle>, PointerDomError> {
        self.Read(|d| d.PopupLifecycleState().pointer_dom_services.clone())
            .and_then(|owner| owner.downcast::<PopupLifecycleServicesHandle>().ok())
            .ok_or(PointerDomError::MissingLifecycleService)
    }
    fn Services(&self) -> Result<Rc<PopupTaskRunner>, PointerDomError> {
        Ok(self.Handle()?.services.clone())
    }
    /// Document::UpdateStyleAndLayoutForNode (html_dialog_element.cc:272-291,
    /// element.cc GetBoundingClientRect / AbsoluteQuads), then one read of
    /// this Document's frame view. The Document must still be its frame's
    /// active one.
    fn ReadLayoutForNode<T>(
        &self,
        node: u64,
        read: impl FnOnce(&FrameView<'_>) -> Result<T, PointerDomError>,
    ) -> Result<T, PointerDomError> {
        let detached = || PointerDomError::Lifecycle("popup Document is detached".into());
        let handle = self.Handle()?;
        let document = self.Read(|d| d.IsActive().then(|| d.RootHandle()));
        let document = document.ok_or_else(detached)?;
        handle
            .host
            .UpdateLifecycle(handle.frame, LifecycleTarget::StyleAndLayoutForNode(node))
            .map_err(|_| detached())?;
        (*handle.host)
            .ReadFrameView(handle.frame, |view| {
                if view.dom.GetDocument().RootHandle() != document {
                    return Err(detached());
                }
                read(view)
            })
            .map_err(|_| detached())?
    }
    fn Id(&self, node: &EventTargetRef) -> Option<u64> {
        interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node)
    }
    // HTMLElement::popoverOpen().
    pub(crate) fn PopoverOpen(&self, node: u64) -> bool {
        self.Read(|d| d.FindNodeById(node).is_some_and(|node| d.PopoverOpen(node)))
    }
    fn Stack(&self, hint: bool) -> Vec<u64> {
        self.Read(|d| {
            if hint {
                d.PopupLifecycleState().hint_stack.clone()
            } else {
                d.PopupLifecycleState().auto_stack.clone()
            }
        })
    }
    fn InvalidateInterest(&self, node: u64) {
        self.Write(|d| {
            if let Some(node) = d.FindNodeById(node) {
                d.InvalidateNodeStyle(node);
            }
        })
    }
    pub(crate) fn InterestForElement(&self, node: u64) -> Option<u64> {
        self.Read(|d| {
            let index = d.FindNodeById(node)?;
            let element = d.Node(index);
            let target = d
                .GetElementAttributeResolvingReferenceTarget(index, "interestfor")
                .or_else(|| d.MenuItemInvokedSubmenu(index))?;
            if !d.IsInTreeScope(index) || !d.IsInTreeScope(target) {
                return None;
            }
            let valid = if element.IsHTMLElement("button") {
                !d.IsDisabledFormControl(index)
            } else if element.IsHTMLElement("a") || element.IsHTMLElement("area") {
                element.FindAttribute("href").is_some()
            } else if element.IsHTMLElement("menuitem") {
                element.FindAttribute("disabled").is_none()
            } else {
                false
            };
            valid.then(|| d.Node(target).Id())
        })
    }
    fn Cancel(&self, node: u64, gained: bool) {
        let task = self.Write(|d| {
            d.PopupLifecycleStateMut()
                .interest_invokers
                .get_mut(&node)
                .and_then(|data| {
                    if gained {
                        data.gained_task.take()
                    } else {
                        data.lost_task.take()
                    }
                })
        });
        if let Some(task) = task {
            if let Ok(services) = self.Services() {
                services.CancelTask(task);
            }
        }
    }
    // Source element.cc:12910-12977; element.h:300-301.
    fn Schedule(&self, node: u64, gained: bool) -> Result<(), PointerDomError> {
        let delay = self.Read(|d| {
            let node = d.FindNodeById(node)?;
            let style = d.ResolvedStyleFor(node)?.ComputedStyle()?;
            if style.IsEnsuredInDisplayNone() {
                return None;
            }
            let delay = if gained {
                style.InterestDelayStart()
            } else {
                style.InterestDelayEnd()
            };
            Some(if delay.IsNormal() {
                if gained {
                    0.5
                } else {
                    0.25
                }
            } else {
                delay.DelaySeconds()
            })
        });
        let Some(delay) = delay.filter(|delay| delay.is_finite()) else {
            return Ok(());
        };
        assert!(delay >= 0.0);
        let target = if gained {
            self.InterestForElement(node)
        } else {
            self.Read(|d| {
                d.PopupLifecycleState()
                    .interest_invokers
                    .get(&node)
                    .and_then(|data| data.active_target)
            })
        };
        let Some(target) = target else {
            return Ok(());
        };
        let services = self.Services()?;
        self.Cancel(node, gained);
        let task = services.PostTask(
            delay,
            if gained {
                PopupTask::InterestGained {
                    invoker: node,
                    target,
                }
            } else {
                PopupTask::InterestLost {
                    invoker: node,
                    target,
                }
            },
        );
        self.Write(|d| {
            let data = d
                .PopupLifecycleStateMut()
                .interest_invokers
                .entry(node)
                .or_default();
            if gained {
                data.gained_task = Some(task);
            } else {
                data.lost_task = Some(task);
            }
        });
        Ok(())
    }
}

/// The Document and MenuSafeTriangle members menu_safe_triangle.cc calls
/// (formerly `MenuSafeTriangleEnvironment`).
impl PopupLifecycle<'_> {
    pub(crate) fn OwningMenuIsList(&self, invoker: u64) -> bool {
        self.Write(|d| {
            if let Some(node) = d.FindNodeById(invoker) {
                d.EnsureMenuItemAncestorCache(node);
            }
        });
        self.Read(|d| {
            d.PopupLifecycleState()
                .menu_item_owners
                .get(&invoker)
                .copied()
                .flatten()
                .and_then(|owner| d.FindNodeById(owner))
                .is_some_and(|node| d.Node(node).IsHTMLElement("menulist"))
        })
    }
    pub(crate) fn LastMousePosition(&self) -> Option<gfx::PointF> {
        // MouseEventManager's last known position (EventHandling, C8b),
        // None while it is unknown.
        self.context.host.LastKnownMousePositionInViewport()
    }
    pub(crate) fn UpdateStyleAndLayoutTreeForElement(&self, node: u64) {
        let Some(focus) = &self.focus else { return };
        focus.lifecycle.UpdateStyleAndLayoutTreeForElement(node);
    }
    pub(crate) fn AbsoluteQuads(
        &self,
        node: u64,
    ) -> Result<Option<Vec<gfx::QuadF>>, PointerDomError> {
        // Element::AbsoluteQuads after UpdateStyleAndLayoutForNode; none
        // without a LayoutObject.
        self.ReadLayoutForNode(node, |view| {
            let output = view
                .LayoutOutput()
                .ok_or(PointerDomError::MissingDialogGeometry(node))?;
            Ok(output.Node(node).map(|node| node.AbsoluteQuads()))
        })
    }
    pub(crate) fn Create(
        &self,
        invoker: u64,
        submenu: u64,
        triangle: gfx::QuadF,
        submenu_quad: gfx::QuadF,
    ) -> Result<MenuTriangleId, PointerDomError> {
        let services = self.Services()?;
        let id = self.Write(|d| {
            let s = d.PopupLifecycleStateMut();
            s.next_menu_triangle_id = s
                .next_menu_triangle_id
                .checked_add(1)
                .expect("MenuSafeTriangle identity exhausted");
            let id = MenuTriangleId(s.next_menu_triangle_id);
            s.menu_triangles.insert(
                id,
                dom::popup_state::MenuSafeTriangleData {
                    invoker: Some(invoker),
                    submenu: Some(submenu),
                    triangle,
                    submenu_quad,
                    deferred_gains: Vec::new(),
                    deferred_losses: Vec::new(),
                    expire_task: None,
                },
            );
            id
        });
        let task = services.PostTask(1.0, PopupTask::MenuTriangleExpire { triangle: id });
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("new source triangle")
                .expire_task = Some(task)
        });
        Ok(id)
    }
    pub(crate) fn SetMenuSafeTriangle(&self, id: Option<MenuTriangleId>) {
        self.Write(|d| {
            let active = &mut d.PopupLifecycleStateMut().active_menu_triangle;
            assert_ne!(
                active.is_none(),
                id.is_none(),
                "Document::SetMenuSafeTriangle changes one live owner"
            );
            *active = id;
        });
    }
    pub(crate) fn GetMenuSafeTriangle(&self) -> Option<MenuTriangleId> {
        self.Read(|d| d.PopupLifecycleState().active_menu_triangle)
    }
    pub(crate) fn Facts(&self, id: MenuTriangleId) -> Option<TriangleFacts> {
        self.Read(|d| {
            let data = d.PopupLifecycleState().menu_triangles.get(&id)?;
            Some(TriangleFacts {
                invoker: data.invoker?,
                submenu: data.submenu?,
                triangle: data.triangle,
                submenu_quad: data.submenu_quad,
            })
        })
    }
    pub(crate) fn MenuStackLen(&self) -> usize {
        self.Read(|d| d.PopupLifecycleState().auto_stack.len())
    }
    pub(crate) fn MenuStackAt(&self, index: usize) -> u64 {
        self.Read(|d| d.PopupLifecycleState().auto_stack[index])
    }
    pub(crate) fn InclusiveFlatAncestor(&self, ancestor: u64, node: u64) -> bool {
        self.Read(|d| {
            d.FindNodeById(ancestor)
                .zip(d.FindNodeById(node))
                .is_some_and(|(ancestor, node)| d.ContainsNodeInTree(ancestor, node, true))
        })
    }
    pub(crate) fn RemoveLosses(&self, id: MenuTriangleId, invoker: u64) -> bool {
        self.Write(|d| {
            let losses = &mut d
                .PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_losses;
            let before = losses.len();
            losses.retain(|data| data.invoker != invoker);
            before != losses.len()
        })
    }
    pub(crate) fn RemoveGains(&self, id: MenuTriangleId, invoker: u64) -> bool {
        self.Write(|d| {
            let gains = &mut d
                .PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_gains;
            let before = gains.len();
            gains.retain(|data| data.invoker != invoker);
            before != gains.len()
        })
    }
    pub(crate) fn UpdateGain(&self, id: MenuTriangleId, invoker: u64, state: InterestState) -> bool {
        self.Write(|d| {
            let gains = &mut d
                .PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_gains;
            if let Some(data) = gains.iter_mut().find(|data| data.invoker == invoker) {
                data.state = state;
                true
            } else {
                false
            }
        })
    }
    pub(crate) fn UpdateLoss(
        &self,
        id: MenuTriangleId,
        invoker: u64,
        cancelable: InterestLostCancelable,
        behavior: InterestLostPopoverBehavior,
    ) -> bool {
        self.Write(|d| {
            let losses = &mut d
                .PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_losses;
            if let Some(data) = losses.iter_mut().find(|data| data.invoker == invoker) {
                data.cancelable = cancelable;
                data.behavior = behavior;
                true
            } else {
                false
            }
        })
    }
    pub(crate) fn PushGain(&self, id: MenuTriangleId, gain: DeferredInterestGain) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_gains
                .push(gain)
        });
    }
    pub(crate) fn PushLoss(&self, id: MenuTriangleId, loss: DeferredInterestLoss) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_losses
                .push(loss)
        });
    }
    pub(crate) fn LossAt(&self, id: MenuTriangleId, index: usize) -> Option<DeferredInterestLoss> {
        self.Read(|d| {
            d.PopupLifecycleState()
                .menu_triangles
                .get(&id)?
                .deferred_losses
                .get(index)
                .copied()
        })
    }
    pub(crate) fn GainAt(&self, id: MenuTriangleId, index: usize) -> Option<DeferredInterestGain> {
        self.Read(|d| {
            d.PopupLifecycleState()
                .menu_triangles
                .get(&id)?
                .deferred_gains
                .get(index)
                .copied()
        })
    }
    pub(crate) fn InterestLost(&self, loss: DeferredInterestLoss) -> Result<(), PointerDomError> {
        element_interest::InterestLost(
            self,
            loss.invoker,
            Some(loss.target),
            loss.cancelable,
            loss.behavior,
        )?;
        Ok(())
    }
    pub(crate) fn InterestGained(&self, gain: DeferredInterestGain) -> Result<(), PointerDomError> {
        element_interest::InterestGained(self, gain.invoker, Some(gain.target), gain.state)?;
        Ok(())
    }
    pub(crate) fn Clear(&self, id: MenuTriangleId, from_timer: bool) {
        let data = self.Write(|d| d.PopupLifecycleStateMut().menu_triangles.remove(&id));
        if !from_timer {
            if let Some(task) = data.and_then(|data| data.expire_task) {
                self.Services()
                    .expect("existing triangle retains task service")
                    .CancelTask(task);
            }
        }
    }
}

// HTMLDialogElement's focus steps on the dialog owner. The steps read the
// Document through DocumentFocusDelegates, which borrows it per query, so the
// writes run between the reads.
impl PopupLifecycle<'_> {
    // dialog->previously_focused_element_ = document.FocusedElement().
    fn SetDialogPreviouslyFocusedElement(&self, dialog: u64, focused: Option<u64>) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .entry(dialog)
                .or_default()
                .previously_focused_element = focused
        });
    }
    // Document::FinalizeAutofocus() of an active Document (the topmost
    // autofocus candidates are done once a dialog or popover focuses).
    fn FinalizeAutofocusIfActive(&self) {
        self.Write(|d| {
            if d.IsActive() {
                d.FinalizeAutofocus();
            }
        });
    }
    // Source: html_dialog_element.cc:58-111 SetFocusForDialogLegacy.
    // FlatTreeTraversal skips the children of nested dialogs, but still
    // considers the nested dialog element itself.
    fn SetFocusForDialogLegacy(&self, dialog: u64) {
        let Some(t) = self.FocusDelegates() else { return };
        if !PopupLifecycle::Connected(self, dialog) {
            return;
        }
        self.SetDialogPreviouslyFocusedElement(dialog, t.FocusedElement());
        let mut control = None;
        let mut node = t.FirstFlatChild(dialog);
        while let Some(current) = node {
            node = t.NextFlatNode(current, dialog, t.IsDialog(current));
            if !t.IsElement(current) {
                continue;
            }
            if t.IsAutofocusable(current) && t.IsFocusable(current) {
                control = Some(current);
                break;
            }
            if control.is_none() && t.IsFocusable(current) {
                control = Some(current);
            }
        }
        let control = control.unwrap_or(dialog);
        if t.IsFocusable(control) {
            PopupLifecycle::Focus(self, control, false);
        } else {
            // Document::ClearFocusedElement with this turn's focus events.
            self.context.host.ClearFocusedElement();
        }
        self.FinalizeAutofocusIfActive();
    }
    // Source: html_dialog_element.cc:672-705 HTMLDialogElement::
    // SetFocusForDialog under DialogNewFocusBehavior.
    fn SetFocusForDialogNewBehavior(&self, dialog: u64) {
        let Some(t) = self.FocusDelegates() else { return };
        self.SetDialogPreviouslyFocusedElement(dialog, t.FocusedElement());
        let mut control = focus_delegate::GetFocusDelegate(&t, dialog, false);
        if t.IsAutofocusable(dialog) {
            control = Some(dialog);
        }
        let control = control.unwrap_or(dialog);
        if t.IsFocusable(control) {
            PopupLifecycle::Focus(self, control, false);
        } else if PopupLifecycle::DialogIsModal(self, dialog) {
            // Document::ClearFocusedElement with this turn's focus events.
            self.context.host.ClearFocusedElement();
        }
        self.FinalizeAutofocusIfActive();
    }
}

/// The HTMLDialogElement, Document and CloseWatcher members
/// html_dialog_element.cc calls (formerly `DialogLifecycleEnvironment`).
impl PopupLifecycle<'_> {
    // HTMLDialogElement::IsOpen (FastHasAttribute(kOpenAttr)).
    pub(crate) fn DialogIsOpen(&self, node: u64) -> bool {
        self.Read(|d| {
            d.FindNodeById(node)
                .is_some_and(|node| d.Node(node).FindAttribute("open").is_some())
        })
    }
    pub(crate) fn Connected(&self, node: u64) -> bool {
        self.Read(|d| {
            d.FindNodeById(node)
                .is_some_and(|node| d.IsConnectedToDocument(node))
        })
    }
    pub(crate) fn BeginClose(&self, node: u64) -> bool {
        self.Write(|d| {
            let data = d.PopupLifecycleStateMut().dialogs.entry(node).or_default();
            if data.is_closing {
                return false;
            }
            data.is_closing = true;
            true
        })
    }
    pub(crate) fn EndClose(&self, node: u64) {
        self.Write(|d| {
            if let Some(data) = d.PopupLifecycleStateMut().dialogs.get_mut(&node) {
                data.is_closing = false;
            }
        });
    }
    pub(crate) fn ToggleEvents(
        &self,
        node: u64,
        opening: bool,
        source: Option<u64>,
        modal: bool,
    ) -> Result<bool, PointerDomError> {
        if !self.Toggle(node, "beforetoggle", !opening, opening, source, opening) {
            return Ok(false);
        }
        if opening
            && (PopupLifecycle::DialogIsOpen(self, node)
                || (modal
                    && (!PopupLifecycle::Connected(self, node)
                        || PopupLifecycle::PopoverOpen(self, node))))
        {
            return Ok(false);
        }
        let services = self.Services()?;
        let (old_open, pending) = self.Write(|d| {
            let data = d.PopupLifecycleStateMut().dialogs.entry(node).or_default();
            let old = data
                .pending_toggle_event
                .map_or(!opening, |event| event.old_open);
            let pending = data.pending_toggle_event_task.take();
            data.pending_toggle_event = Some(PopupToggleEvent {
                old_open: old,
                new_open: opening,
                source,
                composed: source.is_some()
                    && foundation::RuntimeEnabledFeatures::ShadowRootReferenceTargetEnabled(),
            });
            (old, pending)
        });
        if let Some(task) = pending {
            services.CancelTask(task);
        }
        let task = services.PostTask(
            0.0,
            PopupTask::Toggle {
                node,
                old_open,
                new_open: opening,
                source,
                dialog: true,
            },
        );
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .entry(node)
                .or_default()
                .pending_toggle_event_task = Some(task)
        });
        Ok(true)
    }
    pub(crate) fn RemoveOpenAttribute(&self, node: u64) {
        (self.context.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kRemoveAttribute,
            target_node_id: node,
            name: "open".into(),
            ..Default::default()
        });
    }
    pub(crate) fn SetModal(&self, node: u64, modal: bool) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .entry(node)
                .or_default()
                .is_modal = modal;
            if let Some(index) = d.FindNodeById(node) {
                d.InvalidateNodeStyle(index);
            }
        });
    }
    pub(crate) fn EraseOpenDialog(&self, node: u64) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .all_open_dialogs
                .retain(|&id| id != node)
        });
    }
    pub(crate) fn ScheduleDialogForTopLayerRemoval(&self, node: u64) {
        self.Write(|d| {
            if let Some(node) = d.FindNodeById(node) {
                d.ScheduleForTopLayerRemoval(node, PopupTopLayerReason::Dialog);
            }
        });
    }
    pub(crate) fn InertSubtreesChanged(&self) {
        self.Write(|d| d.InvalidateAllStyles());
    }
    pub(crate) fn SetReturnValue(&self, node: u64, value: Option<&[u16]>) {
        if let Some(value) = value {
            self.Write(|d| {
                d.PopupLifecycleStateMut()
                    .dialogs
                    .entry(node)
                    .or_default()
                    .return_value = value.to_vec()
            });
        }
    }
    // Source: html_dialog_element.cc:454-458 ScheduleCloseEvent: the close
    // event goes to Document::EnqueueAnimationFrameEvent and is dispatched
    // by the next animation frame (ScriptedAnimationController::
    // DispatchEvents), after the kDOMManipulation toggle task.
    pub(crate) fn ScheduleCloseEvent(&self, node: u64) -> Result<(), PointerDomError> {
        self.Read(|d| d.EnqueueAnimationFrameEvent(node, "close"));
        Ok(())
    }
    pub(crate) fn DestroyCloseWatcher(&self, node: u64) {
        let watcher = self.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .get_mut(&node)
                .and_then(|data| data.close_watcher.take())
        });
        if let Some(watcher) = watcher {
            self.DestroyWatcher(watcher);
        }
    }
    pub(crate) fn TakePreviousFocus(&self, node: u64) -> Option<u64> {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .dialogs
                .get_mut(&node)
                .and_then(|data| data.previously_focused_element.take())
        })
    }
    pub(crate) fn ContainsFocused(&self, node: u64) -> bool {
        self.Read(|d| {
            self.context.interaction_state.borrow().focused_element
                .and_then(|focused| focused.Index(d))
                .zip(d.FindNodeById(node))
                .is_some_and(|(focused, node)| d.ContainsNodeInTree(node, focused, true))
        })
    }
    pub(crate) fn FocusWithPreventScroll(&self, node: u64) {
        self.FocusWithSelection(
            node,
            interaction_focus::core::dom::element::SelectionBehaviorOnFocus::kNone,
            true,
        );
    }
    pub(crate) fn AddToTopLayer(&self, node: u64) {
        self.Write(|d| {
            if let Some(node) = d.FindNodeById(node) {
                d.AddToTopLayer(node);
            }
        });
    }
    pub(crate) fn AddOpenAttribute(&self, node: u64) {
        (self.context.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: node,
            name: "open".into(),
            ..Default::default()
        });
        self.EnsureOpenDialog(node);
    }
    pub(crate) fn SetCloseWatcherEnabledState(&self, node: u64) {
        let enabled = PopupLifecycle::DialogClosedBy(self, node) != ClosedByState::None;
        let watcher = self.Read(|d| {
            d.PopupLifecycleState()
                .dialogs
                .get(&node)
                .and_then(|data| data.close_watcher)
        });
        if let Some(watcher) = watcher {
            CloseWatcher::setEnabled(self, watcher, enabled);
        }
    }
    pub(crate) fn HidePopoversForDialog(&self, node: u64) -> Result<(), PointerDomError> {
        let endpoint = PopupLifecycle::FindAncestor(
            self,
            node,
            None,
            if self.HintNewBehavior() {
                None
            } else if self.FindAncestor(node, None, Some(true)).is_some() {
                Some(true)
            } else {
                Some(false)
            },
        );
        PopupLifecycle::HideAllPopoversUntil(
            self,
            endpoint,
            HidePopoverFocusBehavior::None,
            HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
        )
    }
    pub(crate) fn InvalidState(&self, message: &'static str) -> PointerDomError {
        PointerDomError::Lifecycle(message.into())
    }
    pub(crate) fn SetRequestClose(&self, node: u64, value: Option<&[u16]>, source: Option<u64>) {
        let watcher = self.Write(|d| {
            let data = d.PopupLifecycleStateMut().dialogs.entry(node).or_default();
            data.request_close_return_value = value.map(|value| value.to_vec());
            data.request_close_source_element = source;
            data.close_watcher
        });
        if let Some(watcher) = watcher {
            CloseWatcher::setEnabled(self, watcher, true);
        }
    }
}

/// The HTMLElement popover and Document members html_element.cc calls
/// (formerly `PopoverLifecycleEnvironment`).
impl PopupLifecycle<'_> {
    pub(crate) fn Ready(&self, node: u64, show: bool) -> bool {
        self.Read(|d| {
            let Some(index) = d.FindNodeById(node) else {
                return false;
            };
            d.IsActive()
                && d.IsPopover(index)
                && d.IsConnectedToDocument(index)
                && d.PopoverOpen(index) != show
                && (!show || (!d.DialogIsModal(index) && d.FullscreenElement() != Some(index)))
        })
    }
    pub(crate) fn Kind(&self, node: u64) -> PopoverValueType {
        self.Read(|d| {
            d.PopupLifecycleState()
                .popovers
                .get(&node)
                .map_or(PopoverValueType::None, |p| p.popover_type)
        })
    }
    pub(crate) fn HintNewBehavior(&self) -> bool {
        foundation::RuntimeEnabledFeatures::PopoverHintNewBehaviorEnabled()
    }
    pub(crate) fn StackLen(&self, hint: bool) -> usize {
        self.Read(|d| {
            if hint {
                d.PopupLifecycleState().hint_stack.len()
            } else {
                d.PopupLifecycleState().auto_stack.len()
            }
        })
    }
    pub(crate) fn StackAt(&self, hint: bool, index: usize) -> u64 {
        self.Read(|d| {
            if hint {
                d.PopupLifecycleState().hint_stack[index]
            } else {
                d.PopupLifecycleState().auto_stack[index]
            }
        })
    }
    pub(crate) fn StackContains(&self, hint: bool, node: u64) -> bool {
        self.Read(|d| {
            if hint {
                d.PopupLifecycleState().hint_stack.contains(&node)
            } else {
                d.PopupLifecycleState().auto_stack.contains(&node)
            }
        })
    }
    pub(crate) fn StackPop(&self, hint: bool) -> Option<u64> {
        self.Write(|d| {
            if hint {
                d.PopupLifecycleStateMut().hint_stack.pop()
            } else {
                d.PopupLifecycleStateMut().auto_stack.pop()
            }
        })
    }
    pub(crate) fn StackPush(&self, hint: bool, node: u64) {
        self.Write(|d| {
            if hint {
                d.PopupLifecycleStateMut().hint_stack.push(node)
            } else {
                d.PopupLifecycleStateMut().auto_stack.push(node)
            }
        });
    }
    pub(crate) fn HintParent(&self) -> Option<u64> {
        self.Read(|d| d.PopupLifecycleState().hint_stack_parent)
    }
    pub(crate) fn SetHintParent(&self, node: Option<u64>) {
        self.Write(|d| d.PopupLifecycleStateMut().hint_stack_parent = node);
    }
    pub(crate) fn HidingNestingCount(&self) -> usize {
        self.Read(|d| d.PopupLifecycleState().popover_hiding_nesting_count)
    }
    pub(crate) fn BeginHide(&self, node: u64) -> bool {
        self.Write(|d| {
            let s = d.PopupLifecycleStateMut();
            let was = s.popovers.get(&node).is_some_and(|p| p.hiding_this_popover);
            if let Some(p) = s.popovers.get_mut(&node) {
                p.hiding_this_popover = true;
            }
            s.popover_hiding_nesting_count += 1;
            was
        })
    }
    pub(crate) fn EndHide(&self, node: u64, was_hiding: bool) {
        self.Write(|d| {
            let s = d.PopupLifecycleStateMut();
            if let Some(p) = s.popovers.get_mut(&node) {
                p.hiding_this_popover = was_hiding;
            }
            s.popover_hiding_nesting_count = s
                .popover_hiding_nesting_count
                .checked_sub(1)
                .expect("balanced ScopedPopoverHiding");
        });
    }
    pub(crate) fn BeginShow(&self) -> bool {
        self.Write(|d| std::mem::replace(&mut d.PopupLifecycleStateMut().popover_showing, true))
    }
    pub(crate) fn EndShow(&self, was: bool) {
        self.Write(|d| d.PopupLifecycleStateMut().popover_showing = was);
    }
    pub(crate) fn ForcedOpen(&self, node: u64) -> bool {
        self.Read(|d| {
            d.PopupLifecycleState()
                .inspector_forced_popovers
                .contains(&node)
        })
    }
    pub(crate) fn BeforeToggle(&self, node: u64, opening: bool, source: Option<u64>) -> bool {
        self.Toggle(node, "beforetoggle", !opening, opening, source, opening)
    }
    pub(crate) fn QueueToggle(
        &self,
        node: u64,
        opening: bool,
        source: Option<u64>,
    ) -> Result<(), PointerDomError> {
        let services = self.Services()?;
        let (old_open, pending) = self.Write(|d| {
            let Some(data) = d.PopupLifecycleStateMut().popovers.get_mut(&node) else {
                return (!opening, None);
            };
            let pending = data.pending_toggle_event_task.take();
            let old = if pending.is_some() {
                !data.pending_toggle_event_started_closed
            } else {
                !opening
            };
            if pending.is_none() {
                data.pending_toggle_event_started_closed = opening;
            }
            (old, pending)
        });
        if let Some(pending) = pending {
            services.CancelTask(pending);
        }
        let task = services.PostTask(
            0.0,
            PopupTask::Toggle {
                node,
                old_open,
                new_open: opening,
                source,
                dialog: false,
            },
        );
        self.Write(|d| {
            if let Some(data) = d.PopupLifecycleStateMut().popovers.get_mut(&node) {
                data.pending_toggle_event_task = Some(task);
            }
        });
        Ok(())
    }
    pub(crate) fn MarkInvokersDirty(&self, node: u64) {
        self.InvalidateInterest(node);
    }
    pub(crate) fn SchedulePopoverForTopLayerRemoval(&self, node: u64) {
        self.Write(|d| {
            if let Some(node) = d.FindNodeById(node) {
                d.ScheduleForTopLayerRemoval(node, PopupTopLayerReason::Popover);
            }
        });
    }
    pub(crate) fn RemoveImmediately(&self, node: u64) {
        self.Write(|d| {
            if let Some(node) = d.FindNodeById(node) {
                d.RemoveFromTopLayerImmediately(node);
            }
        });
    }
    pub(crate) fn CommitHidden(&self, node: u64) {
        self.Write(|d| {
            let Some(index) = d.FindNodeById(node) else {
                return;
            };
            {
                let s = d.PopupLifecycleStateMut();
                s.auto_stack.retain(|&id| id != node);
                s.hint_stack.retain(|&id| id != node);
                if s.hint_stack.is_empty() {
                    s.hint_stack_parent = None;
                }
                if let Some(data) = s.popovers.get_mut(&node) {
                    data.visibility_state = PopoverVisibilityState::Hidden;
                }
            }
            d.SetPopoverInvoker(index, None);
            d.RemoveAllOpenPopover(index);
            d.InvalidateNodeStyle(index);
            if let Some(host) = d.ShadowHost(d.TreeScopeRoot(index)) {
                d.InvalidateNodeStyle(host);
            }
        });
    }
    pub(crate) fn CommitShown(&self, node: u64, invoker: Option<u64>, stack_hint: Option<bool>) {
        self.Write(|d| {
            let Some(index) = d.FindNodeById(node) else {
                return;
            };
            let watcher = stack_hint.map(|_| {
                d.PopupLifecycleStateMut()
                    .CreateCloseWatcher(CloseWatcherOwner::Popover(node))
            });
            // Stack insertion follows after releasing this DOM write borrow.
            {
                let s = d.PopupLifecycleStateMut();
                if let Some(hint) = stack_hint {
                    let stack = if hint {
                        &mut s.hint_stack
                    } else {
                        &mut s.auto_stack
                    };
                    assert!(!stack.contains(&node));
                    stack.push(node);
                }
                let data = s.popovers.entry(node).or_default();
                data.previously_focused_element = None;
                data.visibility_state = PopoverVisibilityState::Showing;
                data.implicit_anchor = invoker;
                data.close_watcher = watcher;
            }
            d.AddToTopLayer(index);
            let source = invoker.and_then(|id| d.FindNodeById(id));
            d.SetPopoverInvoker(index, source);
            d.AddAllOpenPopover(index);
            d.InvalidateNodeStyle(index);
            if let Some(host) = d.ShadowHost(d.TreeScopeRoot(index)) {
                d.InvalidateNodeStyle(host);
            }
        });
        let watcher = self.Read(|d| {
            d.PopupLifecycleState()
                .popovers
                .get(&node)
                .and_then(|data| data.close_watcher)
        });
        if let Some(watcher) = watcher {
            WatcherStack::Add(self, watcher);
        }
    }
    pub(crate) fn LoseInterestWithoutClosing(&self, node: u64) -> Result<(), PointerDomError> {
        if let Some(invoker) = PopupLifecycle::SourceInterestInvoker(self, node) {
            element_interest::InterestLost(
                self,
                invoker,
                Some(node),
                InterestLostCancelable::Cancelable,
                InterestLostPopoverBehavior::DontClosePopovers,
            )?;
        }
        Ok(())
    }
    pub(crate) fn FocusOnShow(&self, node: u64) {
        let Some(focus) = &self.focus else { return };
        focus.lifecycle.UpdateStyleAndLayoutTreeForElement(node);
        let delegates = focus.FocusDelegates(self.navigation.as_deref());
        if delegates.IsDialog(node) {
            self.SetFocusForDialogNewBehavior(node);
            return;
        }
        let control = if delegates.IsAutofocusable(node) {
            Some(node)
        } else {
            focus_delegate::GetAutofocusDelegate(&delegates, node)
        };
        if let Some(control) = control {
            PopupLifecycle::Focus(self, control, false);
            self.FinalizeAutofocusIfActive();
        }
    }
    pub(crate) fn RestoreFocusOnHide(&self, node: u64, focus: HidePopoverFocusBehavior) {
        let (previous, watcher) = self.Write(|d| {
            d.PopupLifecycleStateMut()
                .popovers
                .get_mut(&node)
                .map_or((None, None), |data| {
                    (
                        data.previously_focused_element.take(),
                        data.close_watcher.take(),
                    )
                })
        });
        if let Some(previous) = previous {
            let contains = self.Read(|d| {
                self.context.interaction_state.borrow().focused_element
                    .and_then(|focused| focused.Index(d))
                    .zip(d.FindNodeById(node))
                    .is_some_and(|(focused, node)| d.ContainsNodeInTree(node, focused, false))
            });
            if focus == HidePopoverFocusBehavior::FocusPreviousElement && contains {
                if self.InterestForElement(previous) == Some(node) {
                    self.Write(|d| d.SuppressNextFocusInterest(previous));
                }
                self.Focus(previous, true);
            }
        }
        if let Some(watcher) = watcher {
            self.DestroyWatcher(watcher);
        }
    }
    pub(crate) fn FocusedElement(&self) -> Option<u64> {
        self.context.interaction_state.borrow().focused_element.map(dom::Element::Id)
    }
    pub(crate) fn RememberPreviouslyFocused(&self, node: u64, focused: Option<u64>) {
        self.Write(|d| {
            if let Some(data) = d.PopupLifecycleStateMut().popovers.get_mut(&node) {
                data.previously_focused_element = focused;
            }
        });
    }
    pub(crate) fn FindAncestor(
        &self,
        node: u64,
        invoker: Option<u64>,
        stack_hint: Option<bool>,
    ) -> Option<u64> {
        let mut positions = std::collections::HashMap::new();
        let mut index = 0;
        for hint in [false, true] {
            if stack_hint.is_some_and(|wanted| wanted != hint) {
                continue;
            }
            for node in self.Stack(hint) {
                positions.insert(node, index);
                index += 1;
            }
        }
        positions.insert(node, index);
        let mut best = None;
        for mut candidate in [
            PopupLifecycle::ParentElementOrLocalOwner(self, node),
            invoker,
        ] {
            while let Some(current) = candidate {
                let Some(ancestor) = PopupLifecycle::NearestOpenPopover(self, current)
                else {
                    break;
                };
                if !positions.contains_key(&ancestor) {
                    break;
                }
                if !self.HintNewBehavior()
                    && self.Kind(node) != PopoverValueType::Hint
                    && self.Kind(ancestor) != PopoverValueType::Auto
                {
                    candidate = PopupLifecycle::ParentElementOrLocalOwner(self, ancestor);
                    continue;
                }
                if best.is_none_or(|best| positions[&best] < positions[&ancestor]) {
                    best = Some(ancestor);
                }
                break;
            }
        }
        best
    }
    pub(crate) fn WarningReentrantPopover(&self) {
        eprintln!("rechrom-popup-warning\tbeforetoggle handler opened another popover");
    }
    pub(crate) fn AttributeType(&self, node: u64) -> PopoverValueType {
        self.Read(|d| {
            let Some(node) = d.FindNodeById(node) else {
                return PopoverValueType::None;
            };
            match d
                .Node(node)
                .FindAttribute("popover")
                .map(|attr| attr.value.to_ascii_lowercase())
                .as_deref()
            {
                Some("" | "auto") => PopoverValueType::Auto,
                Some("hint") => PopoverValueType::Hint,
                Some(_) => PopoverValueType::Manual,
                None => PopoverValueType::None,
            }
        })
    }
    pub(crate) fn SetType(&self, node: u64, kind: PopoverValueType) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .popovers
                .entry(node)
                .or_default()
                .popover_type = kind
        });
    }
    pub(crate) fn RemoveData(&self, node: u64) {
        self.Write(|d| {
            if let Some(index) = d.FindNodeById(node) {
                d.SetPopoverInvoker(index, None);
            }
            d.PopupLifecycleStateMut().popovers.remove(&node);
        });
    }
    pub(crate) fn IsMenuList(&self, node: u64) -> bool {
        self.Read(|d| {
            d.FindNodeById(node)
                .is_some_and(|node| d.Node(node).IsHTMLElement("menulist"))
        })
    }
    pub(crate) fn DatalistManagesPopover(&self, node: u64) -> bool {
        self.Read(|d| {
            d.SelectSourceFeatures().customizable_combobox
                && d.FindNodeById(node)
                    .is_some_and(|node| d.Node(node).IsHTMLElement("datalist"))
        })
    }
    pub(crate) fn MaybeCreateMenuTriangle(
        &self,
        node: u64,
        invoker: Option<u64>,
    ) -> Result<(), PointerDomError> {
        if !self.Read(|d| d.PopupLifecycleState().menu_elements_enabled) {
            return Ok(());
        }
        if let Some(invoker) = invoker {
            let submenu = self.Read(|d| {
                let index = d.FindNodeById(invoker)?;
                d.Node(index)
                    .IsHTMLElement("menuitem")
                    .then(|| d.MenuItemInvokedSubmenu(index))
                    .flatten()
                    .map(|n| d.Node(n).Id())
            });
            if submenu == Some(node) {
                menu_safe_triangle::MaybeCreate(self, invoker, node)?;
            }
        }
        Ok(())
    }
    pub(crate) fn RecheckMenuTriangleIfMenuList(&self, node: u64) -> Result<(), PointerDomError> {
        if !PopupLifecycle::IsMenuList(self, node) {
            return Ok(());
        }
        if let Some(id) = PopupLifecycle::GetMenuSafeTriangle(self) {
            menu_safe_triangle::Recheck(self, id)?;
        }
        Ok(())
    }
}

/// The light-dismiss reads html_element.cc and html_dialog_element.cc make
/// (formerly `LightDismissEnvironment`).
impl PopupLifecycle<'_> {
    pub(crate) fn TopmostPopoverOrHint(&self) -> Option<u64> {
        self.Read(|d| {
            d.PopupLifecycleState()
                .hint_stack
                .last()
                .or(d.PopupLifecycleState().auto_stack.last())
                .copied()
        })
    }
    pub(crate) fn NearestOpenPopover(&self, node: u64) -> Option<u64> {
        self.Read(|d| {
            let mut node = d.FindNodeById(node);
            while let Some(index) = node {
                if d.PopoverOpen(index)
                    && d.PopupLifecycleState()
                        .popovers
                        .get(&d.Node(index).Id())
                        .is_some_and(|p| p.popover_type != PopoverValueType::Manual)
                {
                    return Some(d.Node(index).Id());
                }
                node = d.FlatTreeParent(index);
            }
            None
        })
    }
    pub(crate) fn NearestTargetPopoverForInvoker(&self, node: u64) -> Option<u64> {
        let mut node = Some(node);
        while let Some(id) = node {
            let target = self.Read(|d| {
                let index = d.FindNodeById(id)?;
                let n = d.Node(index);
                let command = (n.IsHTMLElement("button") || n.IsHTMLElement("menuitem"))
                    .then(|| d.GetElementAttributeResolvingReferenceTarget(index, "commandfor"))
                    .flatten();
                let popover_target =
                    d.GetElementAttributeResolvingReferenceTarget(index, "popovertarget");
                command
                    .or(popover_target)
                    .or_else(|| self.InterestForElement(id).and_then(|id| d.FindNodeById(id)))
                    .filter(|&target| {
                        d.PopoverOpen(target)
                            && d.PopupLifecycleState()
                                .popovers
                                .get(&d.Node(target).Id())
                                .is_some_and(|p| p.popover_type != PopoverValueType::Manual)
                    })
                    .map(|target| d.Node(target).Id())
            });
            if target.is_some() {
                return target;
            }
            node = PopupLifecycle::FlatTreeParent(self, id);
        }
        None
    }
    pub(crate) fn PopoverStackPosition(&self, popover: Option<u64>) -> usize {
        self.Read(|d| {
            let s = d.PopupLifecycleState();
            popover.map_or(0, |id| {
                s.hint_stack
                    .iter()
                    .position(|&n| n == id)
                    .map(|p| p + s.auto_stack.len() + 1)
                    .or_else(|| s.auto_stack.iter().position(|&n| n == id).map(|p| p + 1))
                    .unwrap_or(0)
            })
        })
    }
    pub(crate) fn PopoverPointerdownTarget(&self) -> Option<u64> {
        self.Read(|d| d.PopupLifecycleState().popover_pointerdown_target)
    }
    pub(crate) fn SetPopoverPointerdownTarget(&self, target: Option<u64>) {
        self.Write(|d| d.PopupLifecycleStateMut().popover_pointerdown_target = target);
    }
    pub(crate) fn HideAllPopoversUntil(
        &self,
        endpoint: Option<u64>,
        focus: HidePopoverFocusBehavior,
        transition: HidePopoverTransitionBehavior,
    ) -> Result<(), PointerDomError> {
        popover_lifecycle::HideAllPopoversUntil(
            self,
            endpoint,
            focus,
            transition,
            &mut Vec::new(),
        )?;
        Ok(())
    }
    pub(crate) fn TopmostOpenDialog(&self) -> Option<u64> {
        self.Read(|d| d.PopupLifecycleState().all_open_dialogs.last().copied())
    }
    pub(crate) fn FlatTreeParent(&self, node: u64) -> Option<u64> {
        self.Read(|d| {
            d.FindNodeById(node)
                .and_then(|node| d.FlatTreeParent(node))
                .map(|node| d.Node(node).Id())
        })
    }
    pub(crate) fn BackdropDialog(&self, node: u64) -> Option<u64> {
        self.Read(|d| {
            let node = d.FindNodeById(node)?;
            let facts = d.PseudoElementFacts(node)?;
            (facts.pseudo_id
                == layout_style::style::computed_style_constants::PseudoId::kPseudoIdBackdrop
                && d.Node(facts.originating_element).IsHTMLElement("dialog"))
            .then(|| d.Node(facts.originating_element).Id())
        })
    }
    pub(crate) fn IsOpenAndActiveDialog(&self, node: u64) -> bool {
        self.Read(|d| {
            d.IsActive()
                && d.FindNodeById(node).is_some_and(|node| {
                    d.Node(node).IsHTMLElement("dialog")
                        && d.Node(node).FindAttribute("open").is_some()
                        && d.IsConnectedToDocument(node)
                })
        })
    }
    pub(crate) fn DialogIsModal(&self, node: u64) -> bool {
        self.Read(|d| {
            d.FindNodeById(node)
                .is_some_and(|node| d.DialogIsModal(node))
        })
    }
    /// HTMLDialogElement's light-dismiss point test (html_dialog_element.cc:
    /// 272-291): the dialog's live bounding client rect contains (x, y).
    pub(crate) fn DialogRectContains(&self, node: u64, x: f64, y: f64) -> Result<bool, PointerDomError> {
        self.ReadLayoutForNode(node, |view| {
            let output = view
                .LayoutOutput()
                .ok_or(PointerDomError::MissingDialogGeometry(node))?;
            let Some(object) = output.Node(node) else {
                // Element::GetBoundingClientRect returns an empty DOMRect when
                // the element has no associated layout object.
                return Ok(false);
            };
            let standardized_zoom = view.dom.GetDocument().StandardizedBrowserZoomEnabled();
            let rect =
                object.HTMLBoundingClientRectForDocument(view.LayoutZoomFactor(), standardized_zoom);
            Ok(x >= rect.x() as f64
                && x < rect.right() as f64
                && y >= rect.y() as f64
                && y < rect.bottom() as f64)
        })
    }
    pub(crate) fn DialogPointerdownTarget(&self) -> Option<u64> {
        self.Read(|d| d.PopupLifecycleState().dialog_pointerdown_target)
    }
    pub(crate) fn SetDialogPointerdownTarget(&self, target: Option<u64>) {
        self.Write(|d| d.PopupLifecycleStateMut().dialog_pointerdown_target = target);
    }
    pub(crate) fn DialogClosedBy(&self, node: u64) -> ClosedByState {
        self.Read(|d| {
            let Some(index) = d.FindNodeById(node) else {
                return ClosedByState::None;
            };
            match d
                .Node(index)
                .FindAttribute("closedby")
                .map(|a| a.value.to_ascii_lowercase())
                .as_deref()
            {
                Some("any") => ClosedByState::Any,
                Some("none") => ClosedByState::None,
                Some("closerequest") => ClosedByState::CloseRequest,
                _ if d.DialogIsModal(index) => ClosedByState::CloseRequest,
                _ => ClosedByState::None,
            }
        })
    }
}

/// The Element interestfor members element.cc calls (formerly
/// `InterestEnvironment`).
impl PopupLifecycle<'_> {
    pub(crate) fn IsInActiveTreeScope(&self, node: u64) -> bool {
        self.Read(|d| {
            d.IsActive()
                && d.FindNodeById(node)
                    .is_some_and(|node| d.IsInTreeScope(node))
        })
    }
    pub(crate) fn ParentElementOrLocalOwner(&self, node: u64) -> Option<u64> {
        self.Read(|d| {
            let mut parent = d.FindNodeById(node).and_then(|node| d.FlatTreeParent(node));
            while let Some(node) = parent {
                if d.Node(node).Type() == dom::DOMNodeType::kElement {
                    return Some(d.Node(node).Id());
                }
                parent = d.FlatTreeParent(node);
            }
            None
        })
    }
    pub(crate) fn SourceInterestInvoker(&self, node: u64) -> Option<u64> {
        let invoker =
            self.Read(|d| d.PopupLifecycleState().interest_targets.get(&node).copied())?;
        self.InterestForElement(invoker).map(|_| invoker)
    }
    pub(crate) fn GetInterestState(&self, node: u64) -> InterestState {
        self.Read(|d| {
            d.PopupLifecycleState()
                .interest_invokers
                .get(&node)
                .map_or(InterestState::NoInterest, |data| data.state)
        })
    }
    pub(crate) fn HasInvokerData(&self, node: u64) -> bool {
        self.Read(|d| {
            d.PopupLifecycleState()
                .interest_invokers
                .contains_key(&node)
        })
    }
    pub(crate) fn TakeSuppressNextFocusInterest(&self, node: u64) -> bool {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .interest_invokers
                .get_mut(&node)
                .is_some_and(|data| std::mem::take(&mut data.suppress_next_focus_interest))
        })
    }
    pub(crate) fn CancelGainedTask(&self, node: u64) {
        self.Cancel(node, true)
    }
    pub(crate) fn CancelLostTask(&self, node: u64) {
        self.Cancel(node, false)
    }
    pub(crate) fn ScheduleGainedTask(&self, node: u64) -> Result<(), PointerDomError> {
        self.Schedule(node, true)
    }
    pub(crate) fn ScheduleLostTask(&self, node: u64) -> Result<(), PointerDomError> {
        self.Schedule(node, false)
    }
    pub(crate) fn DeferGained(
        &self,
        invoker: u64,
        target: u64,
        state: InterestState,
    ) -> Result<bool, PointerDomError> {
        let Some(id) = PopupLifecycle::GetMenuSafeTriangle(self) else {
            return Ok(false);
        };
        menu_safe_triangle::ShouldDeferInterestGained(self, id, invoker, target, state)
    }
    pub(crate) fn DeferLost(
        &self,
        invoker: u64,
        target: u64,
        cancelable: InterestLostCancelable,
        behavior: InterestLostPopoverBehavior,
    ) -> Result<bool, PointerDomError> {
        let Some(id) = PopupLifecycle::GetMenuSafeTriangle(self) else {
            return Ok(false);
        };
        menu_safe_triangle::ShouldDeferInterestLost(self, id, invoker, target, cancelable, behavior)
    }
    pub(crate) fn ForcedInterest(&self, invoker: u64) -> bool {
        self.Read(|d| {
            d.PopupLifecycleState()
                .inspector_forced_interest_invokers
                .contains(&invoker)
        })
    }
    pub(crate) fn DispatchInterest(
        &self,
        kind: &'static str,
        target: u64,
        invoker: u64,
        cancelable: bool,
    ) -> bool {
        let Some(source) = self.context.event_targets.ResolveTarget(invoker) else {
            return false;
        };
        let references = foundation::RuntimeEnabledFeatures::ShadowRootReferenceTargetEnabled();
        let mut event = InterestEvent::new(
            kind,
            source,
            cancelable,
            !references,
            references,
            self.context.clock.as_ref(),
        );
        event.BaseEventMut().SetTrusted(true);
        let event = EventRef::new(event);
        self.context.host.DispatchEvent(target, event.clone());
        let canceled = event.borrow().BaseEvent().defaultPrevented();
        canceled
    }
    pub(crate) fn ChangeInterestState(&self, invoker: u64, target: Option<u64>, state: InterestState) {
        if PopupLifecycle::GetInterestState(self, invoker) == state {
            return;
        }
        if state == InterestState::NoInterest {
            self.Cancel(invoker, true);
            self.Cancel(invoker, false);
        } else {
            self.Cancel(invoker, true);
        }
        self.Write(|d| {
            let s = d.PopupLifecycleStateMut();
            let data = s.interest_invokers.entry(invoker).or_default();
            if state == InterestState::NoInterest {
                s.elements_with_interest.retain(|&n| n != invoker);
                data.active_target = None;
                if let Some(target) = target {
                    s.interest_targets.remove(&target);
                }
            } else if data.state == InterestState::NoInterest {
                s.elements_with_interest.push(invoker);
                data.active_target = target;
            }
            data.state = state;
        });
        self.InvalidateInterest(invoker);
        if let Some(target) = target {
            self.InvalidateInterest(target);
        }
    }
    pub(crate) fn SetSourceInterestInvoker(&self, target: u64, invoker: u64) {
        self.Write(|d| {
            d.PopupLifecycleStateMut()
                .interest_targets
                .insert(target, invoker);
        });
    }
    pub(crate) fn ShowPopoverForInterest(&self, target: u64, invoker: u64) -> Result<(), PointerDomError> {
        if self.Read(|d| {
            d.FindNodeById(target)
                .is_some_and(|target| d.IsPopover(target) && !d.PopoverOpen(target))
        }) {
            popover_lifecycle::ShowPopoverInternal(self, target, Some(invoker))?;
        }
        Ok(())
    }
    pub(crate) fn HidePopoverForInterest(&self, target: u64, invoker: u64) -> Result<(), PointerDomError> {
        if self.PopoverOpen(target) {
            popover_lifecycle::HidePopoverInternal(
                self,
                target,
                Some(invoker),
                HidePopoverFocusBehavior::FocusPreviousElement,
                HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
            )?;
        }
        Ok(())
    }
}

/// The entries EventHandling, the facade and the Page reach: each is the
/// Blink member function its caller invokes, run on this turn's view.
impl PopupLifecycle<'_> {
    /// HTMLElement::HandlePopoverLightDismiss (html_element.cc), from
    /// PointerEventManager on pointerdown / pointerup.
    pub fn HandlePopoverLightDismiss(
        &self,
        event: &PointerEventRef,
        target: &EventTargetRef,
    ) -> Result<(), PointerDomError> {
        let Some(target) = self.Id(target) else {
            return Ok(());
        };
        let kind = event.borrow().BaseEvent().r#type().to_owned();
        pointer_light_dismiss::HandlePopoverLightDismiss(self, &kind, target)
    }
    /// HTMLDialogElement::HandleDialogLightDismiss (html_dialog_element.cc),
    /// from PointerEventManager on pointerdown / pointerup.
    pub fn HandleDialogLightDismiss(
        &self,
        event: &PointerEventRef,
        target: &EventTargetRef,
    ) -> Result<(), PointerDomError> {
        let Some(target) = self.Id(target) else {
            return Ok(());
        };
        let (kind, x, y) = {
            let event = event.borrow();
            (
                event.BaseEvent().r#type().to_owned(),
                event.clientX(),
                event.clientY(),
            )
        };
        pointer_light_dismiss::HandleDialogLightDismiss(self, &kind, target, x, y)
    }
    /// Element::HandlePointerEventsForInterestFor (element.cc).
    pub fn HandlePointerEventsForInterestFor(
        &self,
        target: &EventTargetRef,
        kind: &str,
    ) -> Result<(), PointerDomError> {
        let Some(target) = self.Id(target) else {
            return Ok(());
        };
        element_interest::HandlePointerEventsForInterestFor(self, target, kind)
    }
    /// pointer_event_manager.cc: the Document's optional
    /// AnchorElementInteractionTracker. No tracker is installed (the preloading
    /// heuristics are not connected), so this is the source null-owner branch.
    pub fn AnchorElementInteractionTrackerOnPointerEvent(
        &self,
        _target: &EventTargetRef,
        _event: &PointerEventRef,
    ) {
    }
    /// event_handler.cc:1093-1098. No document tracker is installed, so this
    /// is the source null-owner branch.
    pub fn AnchorElementInteractionTrackerOnMouseMoveEvent(&self, _event: &WebMouseEvent) {}
    /// The Document's posted popup tasks, run when the Page's task runner
    /// reaches them (each one task Blink posts; none is batched).
    pub fn RunPopupTask(&self, task: PopupTask) -> Result<(), PointerDomError> {
        let e = self;
        match task {
            PopupTask::InterestGained { invoker, target } => {
                element_interest::InterestGained(
                    e,
                    invoker,
                    Some(target),
                    InterestState::FullInterest,
                )?;
            }
            PopupTask::InterestLost { invoker, target } => {
                element_interest::InterestLost(
                    e,
                    invoker,
                    Some(target),
                    InterestLostCancelable::Cancelable,
                    InterestLostPopoverBehavior::ClosePopovers,
                )?;
            }
            PopupTask::Toggle {
                node,
                old_open,
                new_open,
                source,
                dialog,
            } => {
                e.Write(|d| {
                    if dialog {
                        if let Some(data) = d.PopupLifecycleStateMut().dialogs.get_mut(&node) {
                            data.pending_toggle_event_task = None;
                            data.pending_toggle_event = None;
                        }
                    } else if let Some(data) = d.PopupLifecycleStateMut().popovers.get_mut(&node) {
                        data.pending_toggle_event_task = None;
                    }
                });
                e.Toggle(node, "toggle", old_open, new_open, source, false);
            }
            PopupTask::DialogClose { node } => {
                let mut event =
                    interaction_event_dispatch::core::dom::events::event::Event::CreateWithInitializer(
                        "close",
                        &EventInit::default(),
                        self.context.clock.as_ref(),
                    );
                event.SetTrusted(true);
                self.context.host.DispatchEvent(node, EventRef::new(event));
            }
            PopupTask::DetailsToggle { node, by_parser } => {
                // html_details_element.cc:58-70: take pending_toggle_event_, then
                // dispatch it, flagging Document::ToggleDuringParsing around a
                // parser-set `open`.
                let pending = e.Write(|d| {
                    d.PopupLifecycleStateMut().details.get_mut(&node).and_then(|data| {
                        data.pending_event_task = None;
                        data.pending_toggle_event.take()
                    })
                });
                if let Some(pending) = pending {
                    if by_parser {
                        e.Write(|d| d.SetDetailsToggleDuringParsing(true));
                    }
                    e.Toggle(node, "toggle", pending.old_open, pending.new_open, None, false);
                    if by_parser {
                        e.Write(|d| d.SetDetailsToggleDuringParsing(false));
                    }
                }
            }
            PopupTask::MenuTriangleExpire { triangle } => {
                if PopupLifecycle::GetMenuSafeTriangle(e) == Some(triangle) {
                    menu_safe_triangle::Finish(e, triangle, true)?;
                }
            }
            PopupTask::SpinButtonRepeatingTimer { spin } => {
                crate::core::html::forms::spin_button_element::SpinButtonElement::new(
                    self.context.clone(),
                    spin,
                )
                .RepeatingTimerFired();
            }
        }
        Ok(())
    }

    pub fn RecheckMenuTriangle(&self) -> Result<(), PointerDomError> {
        if let Some(id) = PopupLifecycle::GetMenuSafeTriangle(self) {
            menu_safe_triangle::Recheck(self, id)?;
        }
        Ok(())
    }

    /// HTMLElement::showPopover / hidePopover (html_element.cc).
    pub fn SetPopoverOpen(
        &self,
        node: u64,
        open: bool,
        source: Option<u64>,
    ) -> Result<(), PointerDomError> {
        let e = self;
        popover_lifecycle::UpdatePopoverAttribute(e, node)?;
        if e.Kind(node) == PopoverValueType::None {
            return Err(PointerDomError::Lifecycle(
                "element is not a popover".into(),
            ));
        }
        if !PopupLifecycle::IsDocumentActive(e) || !PopupLifecycle::Connected(e, node) {
            return Err(PointerDomError::Lifecycle(
                "popover requires a connected active Document".into(),
            ));
        }
        if !e.Ready(node, open) {
            return Ok(());
        }
        if open {
            if e.HintNewBehavior()
                && e.Read(|d| {
                    d.PopupLifecycleState().popover_showing
                        || d.PopupLifecycleState().popover_hiding_nesting_count != 0
                })
            {
                return Err(PointerDomError::Lifecycle(
                    "invalid nested showPopover operation".into(),
                ));
            }
            popover_lifecycle::ShowPopoverInternal(e, node, source)
        } else {
            popover_lifecycle::HidePopoverInternal(
                e,
                node,
                source,
                HidePopoverFocusBehavior::FocusPreviousElement,
                HidePopoverTransitionBehavior::FireEventsAndWaitForTransitions,
            )?;
            Ok(())
        }
    }

    /// HTMLElement::HandleCommandInternal(invoker, command) for the popover
    /// target of a popovertarget invoker (html_form_control_element.cc:487).
    pub fn HandlePopoverInvokerCommand(
        &self,
        popover: u64,
        invoker: u64,
        action: popover_lifecycle::PopoverTriggerAction,
    ) -> Result<(), PointerDomError> {
        popover_lifecycle::HandlePopoverInvokerCommand(self, popover, invoker, action)
    }

    /// Form method=dialog invokes close(), without a cancel event, and preserves
    /// the submitter's exact DOMString as returnValue.
    pub fn CloseDialogForForm(&self, node: u64, result: &[u16]) {
        dialog_lifecycle::Close(self, node, Some(result), None, false)
            .unwrap_or_else(|error| std::panic::panic_any(error));
    }
    pub fn ApplyPopupMutation(&self, mutation: &DOMMutation) -> Result<bool, PointerDomError> {
        let e = self;
        match mutation.mutation_type {
            DOMMutationType::kSetPopoverOpen => {
                self.SetPopoverOpen(
                    mutation.target_node_id,
                    mutation.bool_value,
                    (mutation.source_node_id != 0).then_some(mutation.source_node_id),
                )?;
                Ok(true)
            }
            DOMMutationType::kSetDialogModal => {
                let node = mutation.target_node_id;
                if !e.Read(|d| {
                    d.FindNodeById(node)
                        .is_some_and(|node| d.Node(node).IsHTMLElement("dialog"))
                }) {
                    return Err(PointerDomError::Lifecycle(
                        "dialog method requires a dialog receiver".into(),
                    ));
                }
                if mutation.bool_value {
                    dialog_lifecycle::ShowModal(e, node, None)?;
                } else {
                    dialog_lifecycle::Close(e, node, mutation.utf16_value.as_deref(), None, false)?;
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// HTMLDetailsElement::ParseAttribute's asynchronous `open` branch
    /// (html_details_element.cc:165-183): a non-cancelable ToggleEvent posted as
    /// pending_event_task_. A still-pending event keeps its original oldState, and
    /// replacing the TaskHandle cancels the earlier task. The synchronous
    /// details-content style update ran in DOM at the attribute commit.
    fn QueueDetailsToggle(
        &self,
        change: &dom::attribute_lifecycle::AttributeChange,
    ) -> Result<(), PointerDomError> {
        let e = self;
        let is_open = change.new_value.is_some();
        if is_open == change.old_value.is_some() {
            return Ok(());
        }
        let node = change.node;
        let services = e.Services()?;
        let pending = e.Write(|d| {
            let data = d.PopupLifecycleStateMut().details.entry(node).or_default();
            let old_open = data
                .pending_toggle_event
                .map_or(!is_open, |event| event.old_open);
            data.pending_toggle_event = Some(PopupToggleEvent {
                old_open,
                new_open: is_open,
                source: None,
                composed: false,
            });
            data.pending_event_task.take()
        });
        if let Some(task) = pending {
            services.CancelTask(task);
        }
        let task = services.PostTask(
            0.0,
            PopupTask::DetailsToggle {
                node,
                by_parser: change.reason == dom::attribute_lifecycle::AttributeModificationReason::ByParser,
            },
        );
        e.Write(|d| {
            d.PopupLifecycleStateMut()
                .details
                .entry(node)
                .or_default()
                .pending_event_task = Some(task)
        });
        Ok(())
    }

    /// The attribute-changed / inserted / removed steps of HTMLElement,
    /// HTMLDialogElement and HTMLDetailsElement for the changes DOM recorded
    /// at their commit points, in commit order.
    pub fn DrainPopupLifecycle(&self) -> Result<(), PointerDomError> {
        let e = self;
        let queue = e.Read(|d| d.AttributeLifecycle().clone());
        let mut changes = queue.TakePopupLifecycleChanges();
        while let Some(change) = changes.pop_front() {
            match change {
                dom::attribute_lifecycle::PopupLifecycleChange::Attribute(change) => {
                    let (dialog, details) = e.Read(|d| {
                        d.FindNodeById(change.node).map_or((false, false), |node| {
                            let node = d.Node(node);
                            (node.IsHTMLElement("dialog"), node.IsHTMLElement("details"))
                        })
                    });
                    match change.name.as_str() {
                        "popover" => popover_lifecycle::UpdatePopoverAttribute(e, change.node)?,
                        "open" if details && change.namespace.is_empty() => {
                            e.QueueDetailsToggle(&change)?
                        }
                        "open" if dialog => {
                            let closing = e.Read(|d| {
                                d.PopupLifecycleState()
                                    .dialogs
                                    .get(&change.node)
                                    .is_some_and(|data| data.is_closing)
                            });
                            if !closing {
                                if change.new_value.is_none() {
                                    if foundation::RuntimeEnabledFeatures::DialogCloseWhenOpenRemovedEnabled() {
                                        dialog_lifecycle::Close(e, change.node, None, None, true)?;
                                    } else {
                                        e.EraseOpenDialog(change.node);
                                        e.DestroyCloseWatcher(change.node);
                                    }
                                } else if change.old_value.is_none()
                                    && PopupLifecycle::Connected(e, change.node)
                                {
                                    e.EnsureOpenDialog(change.node);
                                }
                            }
                        }
                        "closedby" if dialog => e.SetCloseWatcherEnabledState(change.node),
                        "interestfor" => {
                            let target = e.Read(|d| {
                                d.PopupLifecycleState()
                                    .interest_invokers
                                    .get(&change.node)
                                    .and_then(|data| data.active_target)
                            });
                            if target != e.InterestForElement(change.node) {
                                e.ChangeInterestState(change.node, target, InterestState::NoInterest);
                            }
                        }
                        _ => {}
                    }
                }
                dom::attribute_lifecycle::PopupLifecycleChange::DialogInserted(node, connected) => {
                    if connected {
                        e.EnsureOpenDialog(node);
                    }
                }
                dom::attribute_lifecycle::PopupLifecycleChange::Removed(node) => {
                    // HTMLElement/HTMLDialogElement::RemovedFrom suppress events
                    // and focus restoration; original rare-data identities survive.
                    if e.PopoverOpen(node) {
                        e.RemoveImmediately(node);
                        e.CommitHidden(node);
                        e.RestoreFocusOnHide(node, HidePopoverFocusBehavior::None);
                    }
                    if e.Read(|d| {
                        d.FindNodeById(node)
                            .is_some_and(|node| d.Node(node).IsHTMLElement("dialog"))
                    }) {
                        e.SetModal(node, false);
                        e.RemoveImmediately(node);
                        e.EraseOpenDialog(node);
                        e.DestroyCloseWatcher(node);
                    }
                    if let Some(target) = e.Read(|d| {
                        d.PopupLifecycleState()
                            .interest_invokers
                            .get(&node)
                            .and_then(|data| data.active_target)
                    }) {
                        e.ChangeInterestState(node, Some(target), InterestState::NoInterest);
                    }
                }
            }
            // A source handler's nested setter completes new facts before this
            // outer continuation resumes with its older siblings.
            for nested in queue.TakePopupLifecycleChanges().into_iter().rev() {
                changes.push_front(nested);
            }
        }
        Ok(())
    }

    /// Document::GetAutofocusDelegate shares ContainerNode's original traversal
    /// and the retained native focusability services used by popover/dialog focus.
    pub fn DocumentAutofocusDelegate(&self) -> Option<u64> {
        let root = self.Read(|document| document.RootHandle().Id());
        focus_delegate::GetAutofocusDelegate(&self.FocusDelegates()?, root)
    }
}
