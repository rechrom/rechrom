use dom::{frame_owner_loading::FrameOwnerNavigation, DOM};
use document_state::LoaderReferrerPolicy;
use url_loader::{RequestDestination, URLRequest};
use navigation_history::FrameLoadType;
use std::{cell::RefCell, rc::Weak};

/// A child frame's owner for its provisional navigation: the owner's request
/// and policy (FrameOwnerNavigation) and the parent frame's current Document
/// the child's Document is created from (a `dom::Node` does not reach its
/// Document).
pub struct ProvisionalFrameOwner {
    pub navigation: FrameOwnerNavigation,
    pub parent: Weak<RefCell<DOM>>,
}

/// FrameLoader's provisional request (frame_loader.cc StartNavigation's
/// `client_navigation_`). Ordinary navigations start on the next frame task.
/// The first parent-initiated empty child navigation can commit during
/// insertion (render_frame_impl.cc:5873-5925).
pub struct ProvisionalNavigation {
    pub request: URLRequest,
    pub load_type: FrameLoadType,
    /// A child frame's owner policy and parent Document; `None` for the
    /// outermost frame.
    pub owner: Option<ProvisionalFrameOwner>,
}

impl ProvisionalNavigation {
    /// FrameLoader::StartNavigation for a frame-owner navigation: the owner's
    /// resource request as a document request, with the owner's load type.
    pub fn ForFrameOwner(navigation: FrameOwnerNavigation, parent: Weak<RefCell<DOM>>) -> Self {
        Self {
            request: ChildFrameDocumentRequest(&navigation),
            load_type: navigation.load_type,
            owner: Some(ProvisionalFrameOwner { navigation, parent }),
        }
    }
}

/// FrameLoader::StartNavigation's request for a frame-owner child navigation:
/// the owner's resource request as a document request.
pub fn ChildFrameDocumentRequest(navigation: &FrameOwnerNavigation) -> URLRequest {
    URLRequest {
        url: navigation.request.url.AsStr().to_owned(),
        method: navigation.request.method.clone(),
        referrer: navigation.request.referrer.clone(),
        referrer_policy: Some(LoaderReferrerPolicy(navigation.request.referrer_policy)),
        headers: navigation.request.headers.clone(),
        body: navigation.request.body.clone(),
        encoded_body: navigation.request.encoded_body.clone(),
        navigation: navigation.request.navigation.clone(),
        destination: RequestDestination::kDocument,
        ..Default::default()
    }
}
