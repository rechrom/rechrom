//! FrameFetchContext's security inputs for one Document's fetcher
//! (core/loader/frame_fetch_context.cc, the fetch client settings object a
//! Document's requests carry: origin, mixed-content settings and the Local
//! Network Access client state). Every frame's Document installs the same
//! pair: HTML images read the Document's current security context, fonts read
//! the requesting Document's.
use crate::DocumentResourceFetcher;
use dom::{Document, DOM};
use loader::document_loader::{
    DeriveRawLocalNetworkClientSecurityState, RawFetchFrameSecurity, RawFetchFrameSettings,
    RawFetchSecurityContext,
};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use weborigin::content_security_policy::CSPRequestPolicy;

/// Install the Document's FrameFetchContext security sources on its fetcher.
pub fn InstallFrameFetchSecurity(resources: &DocumentResourceFetcher, document: Rc<RefCell<DOM>>) {
    resources.SetHTMLImageFetchSecurity(Rc::new(move || {
        FrameFetchSecurity(document.borrow().GetDocument())
    }));
    resources.SetFontFetchSecuritySource(Rc::new(FrameFetchSecurity));
}

/// The fetch security context of a request from `document`, as if its frame
/// were the top frame (BaseFetchContext / FrameFetchContext::
/// GetFetchClientSettingsObject). A child frame's request replaces the top
/// frame with its top Document's (`ForChildFrame`).
pub fn FrameFetchSecurity(document: &Document) -> Arc<RawFetchSecurityContext> {
    let security = document.SecurityContext();
    let client_security = DeriveRawLocalNetworkClientSecurityState(
        security.AddressSpace(),
        security.IsSecureContext(),
        false,
        false,
        false,
    );
    let frame = RawFetchFrameSecurity {
        origin: security.Origin().ProtectedOriginForRequest(),
        settings: RawFetchFrameSettings {
            strict_mixed_content_checking: false,
            strictly_block_blockable_mixed_content: false,
            allow_running_insecure_content: false,
        },
        block_all_mixed_content: document
            .ContentSecurityPolicy()
            .PrepareRequestURL(document.BaseURL().AsStr())
            .block_all_mixed_content,
    };
    Arc::new(RawFetchSecurityContext {
        current_frame: Some(frame.clone()),
        top_frame: Some(frame),
        current_frame_is_top: true,
        content_settings_client: None,
        mixed_content_autoupgrade: true,
        local_network_access_checks: false,
        target_address_space: security.AddressSpace(),
        local_network_access_client_security_state: Some(client_security),
        block_local_request: false,
        local_network_access_policy: None,
        keepalive_redirect_frame: None,
        address_space_overrides: None,
    })
}

/// A child frame's request security: its own frame facts under its top
/// frame's (MixedContentChecker reads both the requesting and the top frame).
pub fn FrameFetchSecurityForChildFrame(
    document: &Document,
    top: &Document,
) -> Arc<RawFetchSecurityContext> {
    let mut security = FrameFetchSecurity(document);
    let top_security = FrameFetchSecurity(top);
    let context = Arc::get_mut(&mut security).expect("new request security inputs");
    context.current_frame_is_top = false;
    context.top_frame = top_security.current_frame.clone();
    security
}
