//! LocalFrame::LocalFrame (core/frame/local_frame.cc), LocalFrameClient,
//! ChromeClient and FrameScheduler. Only this adapter holds the original
//! clients. Give every component the routed interfaces before it can attach.
mod chrome;
mod navigation;
mod scheduler;
mod view;

use super::{FrameAttachment, InteractionDocument, InteractionFrameId, OutputDestination};
use crate::embedder::frame::doors::*;
use crate::embedder::navigation::{
    html_anchor_element::{
        AnchorNavigationLookup, AnchorNavigationPending, AnchorNavigationTarget,
        IAnchorNavigationClient,
    },
    DefaultActionsHost, DownloadNavigateEventParams, FrameLoadRequest, FrameNavigationTarget,
    NavigateDispatchResult, NavigationPolicy, ReferrerPolicy, ResourceRequest, ScriptInvocation,
};
use crate::output::{InteractionOutput, OutputMutation};
use interaction_hit_testing::frame::{
    ColorChooserRequest, DragImageRequest, DragImageResult, EditingStyleAnswer, EditingStyleQuery,
    FileChooserProbe, FileChooserRequest, FrameMutation, FrameRef, FrameView, FrameViewError,
    LifecycleTarget, PopupMenuRequest, ScrollQuery,
};
use interaction_input::{
    base::time::time::TimeTicks, ui::events::keyboard_modifiers::NativeKeyboardModifiers,
};
use std::{
    cell::RefCell,
    io,
    rc::{Rc, Weak},
    sync::Arc,
    time::{Duration, Instant},
};

/// A synchronous call to the original frame's host. A receiver can consume
/// an output without forwarding it. No caller retries a rejected request.
pub struct HostOutput<'a> {
    /// Frame whose document issued the call.
    pub frame: InteractionFrameId,
    /// The explicit frame supplied to the Page's ChromeClient or scheduler.
    pub target: InteractionFrameId,
    pub mutation: HostMutation<'a>,
    clients: &'a RoutedClients,
}

pub enum HostMutation<'a> {
    SetTouchAction(foundation::TouchAction),
    StartDragging(SystemDragRequest, &'a mut SystemDragSupport),
    TakeFocus(FocusType),
    WriteClipboard(
        &'a PrimaryClipboardSnapshot,
        &'a mut Result<(), ClipboardHostError>,
    ),
    EnumerateDroppedDirectory(u64, Arc<fileapi::File>, &'a mut bool),
    OpenPopupMenu(PopupMenuRequest, &'a mut bool),
    ClosePopupMenu {
        document: u128,
        select: u64,
    },
    FileChooserOpened {
        document: u128,
        input: u64,
        multiple: bool,
        result: &'a mut FileChooserProbe,
    },
    OpenFileChooser(FileChooserRequest, &'a mut bool),
    OpenColorChooser(ColorChooserRequest, &'a mut bool),
    ScheduleVisualUpdate,
    RequestAnimationFrame,
    ScrollbarGesture(ScrollbarGesture, &'a mut io::Result<()>),
    Navigate(Rc<FrameLoadRequest>, NavigationPolicy),
    NavigateDroppedURL {
        url: &'a str,
        foreground: bool,
        user_activation: bool,
    },
    StopAllLoaders(&'a dyn DefaultActionsHost),
    PrepareFormNavigation(
        &'a FrameNavigationTarget,
        &'a dyn DefaultActionsHost,
        &'a mut bool,
    ),
    ReportPartitioningBlobURLIssue(&'a str),
    DidChangeInitialScrollState,
    PrefetchDNS(&'a str),
    FindOrCreateFrameForNavigation(
        &'a Rc<FrameLoadRequest>,
        &'a str,
        &'a mut AnchorNavigationLookup,
    ),
    NavigateStandard(
        &'a dyn AnchorNavigationTarget,
        Rc<FrameLoadRequest>,
        Option<&'a dyn ScriptInvocation>,
    ),
    DownloadURL(Rc<ResourceRequest>),
    FetchLinkAuditPing(Option<&'a dyn ScriptInvocation>, Rc<ResourceRequest>),
    DispatchNavigateEvent(
        &'a dyn ScriptInvocation,
        DownloadNavigateEventParams,
        &'a mut NavigateDispatchResult,
    ),
    InformAboutCanceledNavigationDropped(&'a dyn ScriptInvocation),
}

impl HostOutput<'_> {
    /// Navigation can reuse the frame id while a listener is on the stack.
    pub fn Apply(self, current: &RefCell<dom::DOM>) {
        if !std::ptr::eq(self.clients.document.as_ptr(), current) {
            return;
        }
        let frame = self.target;
        let chrome = &self.clients.chrome;
        let scheduler = &self.clients.scheduler;
        let client = &self.clients.client;
        use HostMutation as M;
        match self.mutation {
            M::SetTouchAction(action) => chrome.SetTouchAction(frame, action),
            M::StartDragging(request, result) => *result = chrome.StartDragging(frame, request),
            M::TakeFocus(direction) => chrome.TakeFocus(direction),
            M::WriteClipboard(snapshot, result) => *result = chrome.WriteClipboard(snapshot),
            M::EnumerateDroppedDirectory(target, directory, result) => {
                *result = chrome.EnumerateDroppedDirectory(frame, target, directory)
            }
            M::OpenPopupMenu(request, result) => *result = chrome.OpenPopupMenu(frame, request),
            M::ClosePopupMenu { document, select } => {
                chrome.ClosePopupMenu(frame, document, select)
            }
            M::FileChooserOpened {
                document,
                input,
                multiple,
                result,
            } => *result = chrome.FileChooserOpened(frame, document, input, multiple),
            M::OpenFileChooser(request, result) => *result = chrome.OpenFileChooser(frame, request),
            M::OpenColorChooser(request, result) => {
                *result = chrome.OpenColorChooser(frame, request)
            }
            M::ScheduleVisualUpdate => scheduler.ScheduleVisualUpdate(frame),
            M::RequestAnimationFrame => scheduler.RequestAnimationFrame(frame),
            M::ScrollbarGesture(request, result) => *result = scheduler.PostInputToImpl(request),
            M::Navigate(request, policy) => client.Navigate(request, policy),
            M::NavigateDroppedURL {
                url,
                foreground,
                user_activation,
            } => client.NavigateDroppedURL(url, foreground, user_activation),
            M::StopAllLoaders(events) => client.StopAllLoaders(events),
            M::PrepareFormNavigation(target, events, result) => {
                *result = client.PrepareFormNavigation(target, events)
            }
            M::ReportPartitioningBlobURLIssue(url) => client.ReportPartitioningBlobURLIssue(url),
            M::DidChangeInitialScrollState => client.DidChangeInitialScrollState(),
            M::PrefetchDNS(url) => client.PrefetchDNS(url),
            M::FindOrCreateFrameForNavigation(request, target, result) => {
                *result = client.FindOrCreateFrameForNavigation(request, target)
            }
            M::NavigateStandard(target, request, invocation) => {
                target.NavigateStandardWithInvocation(request, invocation)
            }
            M::DownloadURL(request) => client.DownloadURL(request),
            M::FetchLinkAuditPing(invocation, request) => {
                client.FetchLinkAuditPing(invocation, request)
            }
            M::DispatchNavigateEvent(invocation, params, result) => {
                *result = client.DispatchNavigateEvent(invocation, params)
            }
            M::InformAboutCanceledNavigationDropped(invocation) => {
                client.InformAboutCanceledNavigationDropped(invocation)
            }
        }
    }
}

pub(super) struct RoutedClients {
    frame: InteractionFrameId,
    document: Weak<RefCell<dom::DOM>>,
    output: Weak<OutputDestination>,
    host: Rc<dyn FrameHost>,
    client: Rc<dyn LocalFrameClient>,
    chrome: Rc<dyn ChromeClient>,
    scheduler: Rc<dyn FrameScheduler>,
    this: Weak<Self>,
}

impl RoutedClients {
    pub(super) fn Bind(
        attachment: FrameAttachment,
        frame: InteractionFrameId,
        document: &InteractionDocument,
        output: &Rc<OutputDestination>,
    ) -> FrameAttachment {
        let clients = Rc::new_cyclic(|this| Self {
            frame,
            document: Rc::downgrade(document),
            output: Rc::downgrade(output),
            host: attachment.host,
            client: attachment.client,
            chrome: attachment.chrome,
            scheduler: attachment.scheduler,
            this: this.clone(),
        });
        FrameAttachment {
            host: clients.clone(),
            chrome: clients.clone(),
            client: clients.clone(),
            scheduler: clients,
            editing: attachment.editing,
            event_handler_registry: attachment.event_handler_registry,
        }
    }
    fn Emit(&self, mutation: HostMutation<'_>) {
        self.EmitTo(self.frame, mutation);
    }
    fn EmitTo(&self, target: InteractionFrameId, mutation: HostMutation<'_>) {
        if let Some(slot) = self.output.upgrade() {
            slot.Emit(OutputMutation::Host(HostOutput {
                frame: self.frame,
                target,
                mutation,
                clients: self,
            }));
        }
    }
}
