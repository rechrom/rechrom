//! FrameLoader's child-frame navigation requests and HistoryItem request
//! replay. Chromium core/loader/history_item.cc GenerateResourceRequest,
//! core/loader/frame_loader.cc StartNavigation (a frame-owner child's
//! request) and the joint-history restore of a child's initial navigation
//! (FrameLoader::CommitNavigation reading the parent's HistoryItem children).
//!
//! Values only: the Page keeps the frame tree, chooses the frame and routes
//! the resulting `FrameOwnerNavigation`.
use dom::frame_owner_loading::{
    FrameOwnerNavigation, FrameOwnerNavigationReason, FrameOwnerPolicy,
    FrameOwnerResourceRequest,
};
use dom::persistent_document::PersistentDocument;
use loader_network::{ReferrerPolicy as NetworkReferrerPolicy, URLRequest};
use navigation_history::{
    FrameLoadType, HistoryItemSnapshot, NavigationRequestMetadata, ReferrerPolicy,
    WebNavigationType,
};
use std::sync::Arc;

/// network::mojom::ReferrerPolicy for a Blink network::mojom::ReferrerPolicy
/// held by a HistoryItem or FrameLoadRequest.
pub fn LoaderReferrerPolicy(policy: ReferrerPolicy) -> NetworkReferrerPolicy {
    match policy {
        ReferrerPolicy::Default | ReferrerPolicy::StrictOriginWhenCrossOrigin => {
            NetworkReferrerPolicy::StrictOriginWhenCrossOrigin
        }
        ReferrerPolicy::Never => NetworkReferrerPolicy::NoReferrer,
        ReferrerPolicy::NoReferrerWhenDowngrade => NetworkReferrerPolicy::NoReferrerWhenDowngrade,
        ReferrerPolicy::Origin => NetworkReferrerPolicy::Origin,
        ReferrerPolicy::OriginWhenCrossOrigin => NetworkReferrerPolicy::OriginWhenCrossOrigin,
        ReferrerPolicy::SameOrigin => NetworkReferrerPolicy::SameOrigin,
        ReferrerPolicy::StrictOrigin => NetworkReferrerPolicy::StrictOrigin,
        ReferrerPolicy::Always => NetworkReferrerPolicy::UnsafeUrl,
    }
}

/// The inverse of `LoaderReferrerPolicy`: the history/frame-request policy a
/// fetch context's referrer policy names.
pub fn HistoryReferrerPolicy(policy: NetworkReferrerPolicy) -> ReferrerPolicy {
    match policy {
        NetworkReferrerPolicy::NoReferrer => ReferrerPolicy::Never,
        NetworkReferrerPolicy::NoReferrerWhenDowngrade => ReferrerPolicy::NoReferrerWhenDowngrade,
        NetworkReferrerPolicy::Origin => ReferrerPolicy::Origin,
        NetworkReferrerPolicy::OriginWhenCrossOrigin => ReferrerPolicy::OriginWhenCrossOrigin,
        NetworkReferrerPolicy::SameOrigin => ReferrerPolicy::SameOrigin,
        NetworkReferrerPolicy::StrictOrigin => ReferrerPolicy::StrictOrigin,
        NetworkReferrerPolicy::StrictOriginWhenCrossOrigin => {
            ReferrerPolicy::StrictOriginWhenCrossOrigin
        }
        NetworkReferrerPolicy::UnsafeUrl => ReferrerPolicy::Always,
    }
}

/// HistoryItem::GenerateResourceRequest replay fields shared by native History,
/// Navigation traversal, and the browser's Back/Reload producer. The caller
/// retains navigation provenance and destination/entry-array metadata.
pub fn RestoreHistoryRequest(request: &mut URLRequest, item: &HistoryItemSnapshot) {
    request.referrer = item.referrer.clone();
    request.referrer_policy = Some(LoaderReferrerPolicy(item.referrer_policy));
    request.encoded_body = item.form_data.clone();
    request.body.clear();
    request.method = if item.form_data.is_some() {
        "POST"
    } else {
        "GET"
    }
    .into();
    request
        .headers
        .retain(|(name, _)| !name.eq_ignore_ascii_case("content-type"));
    if item.form_data.is_some() {
        if let Some(content_type) = &item.form_content_type {
            request
                .headers
                .push(("Content-Type".into(), content_type.clone()));
        }
    }
}

/// The browser-initiated request replaying `item` into a frame
/// (GenerateResourceRequest plus its per-frame navigation metadata).
pub fn HistoryItemRequest(
    item: &Arc<HistoryItemSnapshot>,
    load_type: FrameLoadType,
    navigation_type: WebNavigationType,
    requestor_origin: Option<navigation_history::RequestorOrigin>,
) -> URLRequest {
    let mut request = URLRequest {
        url: item.url.clone(),
        ..Default::default()
    };
    RestoreHistoryRequest(&mut request, item);
    request.navigation = Some(NavigationRequestMetadata::ForHistoryItem(
        item.clone(),
        load_type,
        navigation_type,
        requestor_origin,
    ));
    request
}

/// FrameLoader::StartNavigation's request for a navigation of an existing
/// child frame (script location changes, targeted links and forms, history
/// traversal): the URL completed against the frame's current Document, the
/// frame's fetch-context referrer policy, and the owner's sandbox/container
/// policy.
pub fn ChildFrameNavigation(
    owner: dom::Node,
    policy: FrameOwnerPolicy,
    document: &PersistentDocument,
    referrer_policy: NetworkReferrerPolicy,
    request: URLRequest,
    load_type: FrameLoadType,
) -> FrameOwnerNavigation {
    FrameOwnerNavigation {
        owner,
        request: FrameOwnerResourceRequest {
            url: document.CompleteURLValue(&request.url),
            method: request.method,
            referrer: request.referrer,
            headers: request.headers,
            body: request.body,
            encoded_body: request.encoded_body,
            navigation: request.navigation,
            referrer_policy: HistoryReferrerPolicy(request.referrer_policy.unwrap_or(referrer_policy)),
            trust_token: None,
            bypass_cache: false,
            skip_service_worker: false,
        },
        policy,
        load_type,
        reason: FrameOwnerNavigationReason::FrameNavigation,
        is_container_initiated: false,
    }
}

/// Joint session history for a child's initial navigation: when the parent
/// restores a HistoryItem tree, the new child loads its own saved item
/// instead of the owner's src. The load type follows the parent's traversal
/// (BackForward otherwise). Returns false when `navigation` is not the
/// owner's initial navigation and so keeps its own request.
pub fn RestoreChildFrameNavigation(
    navigation: &mut FrameOwnerNavigation,
    item: Arc<HistoryItemSnapshot>,
    parent_load_type: Option<FrameLoadType>,
    document: &PersistentDocument,
) -> bool {
    if navigation.reason != FrameOwnerNavigationReason::InitialFrameNavigation {
        return false;
    }
    let load_type = parent_load_type
        .filter(|load| load.IsTraversal())
        .unwrap_or(FrameLoadType::BackForward);
    let mut request = URLRequest {
        url: item.url.clone(),
        ..Default::default()
    };
    RestoreHistoryRequest(&mut request, &item);
    navigation.request.url = document.CompleteURLValue(&item.url);
    navigation.request.method = request.method;
    navigation.request.referrer = request.referrer;
    navigation.request.referrer_policy = item.referrer_policy;
    navigation.request.headers = request.headers;
    navigation.request.body = request.body;
    navigation.request.encoded_body = request.encoded_body;
    navigation.request.navigation = Some(NavigationRequestMetadata::ForHistoryItem(
        item,
        load_type,
        WebNavigationType::Determine(load_type, false, false),
        None,
    ));
    navigation.load_type = load_type;
    true
}
