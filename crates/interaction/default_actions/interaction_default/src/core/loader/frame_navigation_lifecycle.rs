//! LocalFrame navigation guards, Frame's versioned form task, and the
//! FrameLoader ClientNavigationState. Chromium local_frame.h:496,1046-1047;
//! local_frame.cc:2043,2541-2548; frame.cc:639-668;
//! frame_loader.cc:1376-1381,1835-1854.
use super::frame_load_request::FrameLoadRequest;
use interaction_hit_testing::frame::FrameTaskHandle;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use navigation_history::FrameLoadType;
struct ClientNavigationState {
    url: String,
}
#[derive(Clone)]
pub struct ClientNavigationIdentity(Rc<ClientNavigationState>);
impl PartialEq for ClientNavigationIdentity {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ClientNavigationIdentity {}
#[derive(Default)]
pub struct FrameNavigationLifecycle {
    navigation_disable_count: Cell<u32>,
    /// Frame::form_submit_navigation_task_: the TaskHandle of the pending
    /// form submission, posted on the frame's kDOMManipulation runner (its
    /// body waits in the frame's Interaction task queue, back through
    /// `InteractionMutation::RunTask`).
    form_task: Cell<Option<FrameTaskHandle>>,
    form_version: Cell<u64>,
    client_navigation: RefCell<Option<Rc<ClientNavigationState>>>,
    parser_aborted_sticky_feature: Cell<bool>,
}
pub struct FrameNavigationDisabler {
    frame: Rc<FrameNavigationLifecycle>,
}
impl FrameNavigationDisabler {
    pub fn new(frame: Rc<FrameNavigationLifecycle>) -> Self {
        frame.navigation_disable_count.set(
            frame
                .navigation_disable_count
                .get()
                .checked_add(1)
                .expect("source navigation guard"),
        );
        Self { frame }
    }
}
impl Drop for FrameNavigationDisabler {
    fn drop(&mut self) {
        self.frame.navigation_disable_count.set(
            self.frame
                .navigation_disable_count
                .get()
                .checked_sub(1)
                .expect("balanced navigation guard"),
        );
    }
}
impl FrameNavigationLifecycle {
    pub fn IsNavigationAllowed(&self) -> bool {
        self.navigation_disable_count.get() == 0
    }
    pub fn RegisterParserAbortedStickyFeature(&self) {
        self.parser_aborted_sticky_feature.set(true);
    }
    pub fn ParserAbortedBlocksBackForwardCache(&self) -> bool {
        self.parser_aborted_sticky_feature.get()
    }
    pub fn BeginClientNavigation(&self, url: String) {
        *self.client_navigation.borrow_mut() = Some(Rc::new(ClientNavigationState { url }));
    }
    pub fn ClientNavigationURL(&self) -> Option<String> {
        self.client_navigation
            .borrow()
            .as_ref()
            .map(|state| state.url.clone())
    }
    pub fn ClientNavigationIdentity(&self) -> Option<ClientNavigationIdentity> {
        self.client_navigation
            .borrow()
            .as_ref()
            .map(|state| ClientNavigationIdentity(state.clone()))
    }
    pub fn ClearClientNavigation(&self) -> bool {
        self.client_navigation.borrow_mut().take().is_some()
    }
    /// Frame::ScheduleFormSubmission (frame.cc:639-668): the new form task's
    /// handle replaces the pending one, whose TaskHandle the caller cancels
    /// (assigning `form_submit_navigation_task_` drops the old handle), and
    /// the task version advances. Returns the replaced handle.
    pub fn SetFormSubmissionTask(&self, handle: FrameTaskHandle) -> Option<FrameTaskHandle> {
        let old = self.form_task.replace(Some(handle));
        let version = self
            .form_version
            .get()
            .checked_add(1)
            .expect("form task version");
        self.form_version.set(version);
        old
    }
    /// The body of a form submission task: it navigates only while the
    /// originating form's submission token is current
    /// (HTMLFormElement::ScheduleFormSubmission's task versioning). A new
    /// auxiliary context has no target Frame until its host creates it; its
    /// token supplies cancellation without replacing an unrelated pending
    /// task on the source frame.
    pub fn FormSubmissionTask(
        token: Option<crate::core::html::forms::html_form_element::FormSubmissionTaskToken>,
        navigate: Box<dyn FnOnce()>,
    ) -> Box<dyn FnOnce()> {
        Box::new(move || {
            if token.as_ref().is_none_or(|token| token.IsCurrent()) {
                navigate();
            }
        })
    }
    /// Frame::CancelFormSubmission: the pending form task's handle, for the
    /// caller to cancel on the frame's task runner.
    pub fn TakeFormSubmissionTask(&self) -> Option<FrameTaskHandle> {
        self.form_task.take()
    }
}
/// local_frame.cc:646-699 with the source Form() branch (same-URL replacement
/// is unconditionally excluded for forms at cc:620-623).
pub fn NavigationShouldReplaceFormHistory(
    request: &FrameLoadRequest,
    load: FrameLoadType,
    trivial_session_history: bool,
    origin_window_is_target: bool,
    load_event_finished: bool,
    has_transient_user_activation: bool,
) -> bool {
    if load != FrameLoadType::Standard {
        return false;
    }
    if request.force_history_push.get() {
        assert!(!trivial_session_history);
        return false;
    }
    if trivial_session_history {
        return true;
    }
    if !origin_window_is_target {
        return false;
    }
    if load_event_finished || has_transient_user_activation {
        return false;
    }
    true
}

/// FrameLoader::ShouldPerformFragmentNavigation, frame_loader.cc:1636-1653.
/// Facts are read from the original Frame/Document before navigate dispatch.
pub fn ShouldPerformFragmentNavigation(
    http_method: &str,
    load: FrameLoadType,
    url: &str,
    current_url: &str,
    is_provisional: bool,
    is_frameset: bool,
) -> bool {
    if !http_method.eq_ignore_ascii_case("GET")
        || load.IsReload()
        || load.IsTraversal()
        || is_provisional
        || is_frameset
    {
        return false;
    }
    let (Ok(mut destination), Ok(mut current)) =
        (url::Url::parse(url), url::Url::parse(current_url))
    else {
        return false;
    };
    if destination.fragment().is_none() {
        return false;
    }
    destination.set_fragment(None);
    current.set_fragment(None);
    destination == current
}
