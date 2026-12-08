//! PingLoader (core/loader/ping_loader.cc): the hyperlink-auditing ping an
//! anchor's `ping` attribute sends when the link is followed. It is a
//! keepalive, no-cors, credentialed request from the anchor's Document with
//! the ping CSP context, fetched through that Document's fetcher.
use crate::frame_fetch_context::{FrameFetchSecurity, FrameFetchSecurityForChildFrame};
use crate::{DocumentResourceFetcher, RawResourceFetchOptions};
use dom::Document;
use loader::network::{
    FetchCredentialsMode, FetchMode, FetchOrigin, FetchRedirectMode, URLRequest,
};
use weborigin::content_security_policy::{CSPRequestContext, CSPWorld};

/// PingLoader::SendLinkAuditPing (ping_loader.cc): send `request` from
/// `document` through its `resources`. `top` is the top frame's Document when
/// `document` is a child frame's (its mixed-content check reads both);
/// `world` is the script world that followed the link (main when none).
pub fn SendLinkAuditPing(
    resources: &DocumentResourceFetcher,
    document: &Document,
    top: Option<&Document>,
    request: URLRequest,
    world: CSPWorld,
) -> loader::fetch::RawResource {
    let origin = document.SecurityContext().Origin();
    let requestor_origin = match origin.Tuple() {
        Some(tuple) => FetchOrigin::Tuple {
            scheme: tuple.scheme.clone(),
            host: tuple.host.clone(),
            port: tuple.port,
        },
        None => FetchOrigin::Opaque(origin.OpaqueNonce().expect("original opaque request origin")),
    };
    let security = match top {
        Some(top) => FrameFetchSecurityForChildFrame(document, top),
        None => FrameFetchSecurity(document),
    };
    resources.FetchRawKeepalive(
        request,
        RawResourceFetchOptions {
            security,
            context: CSPRequestContext::Ping,
            world,
            requestor_origin,
            mode: FetchMode::NoCors,
            credentials: FetchCredentialsMode::Include,
            redirect: FetchRedirectMode::Follow,
        },
    )
}
