// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/common/loader/network_utils.cc:20-94;
// content/common/content_constants_internal.h:22-47;
// content/public/browser/frame_accept_header.cc:16-34;
// content/browser/loader/navigation_url_loader_impl.cc:688-690;
// services/network/public/cpp/constants.cc:26.
//! The Accept request header of each request: a frame navigation carries
//! content's kFrameAcceptHeaderValue (NavigationURLLoaderImpl::Start sets
//! it over any other value), a subresource Blink's per-destination value
//! (network_utils::SetAcceptHeader). Servers negotiate on it: a document
//! request accepting only `*/*` is answered with a non-HTML representation
//! or a 404 by content-negotiating servers.
#![allow(non_snake_case)]

use crate::{RequestDestination, URLRequest};

// content_constants_internal.h:32-35 (ENABLE_DAV1D_DECODER: the AVIF codec
// is built in; JXL is not). Signed exchanges are not handled, so
// FrameAcceptHeaderValue appends no kAcceptHeaderSignedExchangeSuffix.
const FRAME_ACCEPT_HEADER_VALUE: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8";
// network_utils.cc:21.
const STYLESHEET_ACCEPT_HEADER: &str = "text/css,*/*;q=0.1";
// network_utils.cc:39-56 ImageAcceptHeader (ENABLE_DAV1D_DECODER).
const IMAGE_ACCEPT_HEADER: &str = "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8";
// services/network/public/cpp/constants.cc:26.
const DEFAULT_ACCEPT_HEADER_VALUE: &str = "*/*";

fn SetHeader(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
    headers.push((name.to_owned(), value.to_owned()));
}

fn SetHeaderIfMissing(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if !headers.iter().any(|(existing, _)| existing.eq_ignore_ascii_case(name)) {
        headers.push((name.to_owned(), value.to_owned()));
    }
}

/// The Accept header `request` carries to the network.
pub(crate) fn SetAcceptHeader(request: &URLRequest, headers: &mut Vec<(String, String)>) {
    // A document load is a frame navigation (browser- or renderer-initiated,
    // main frame or iframe): NavigationURLLoaderImpl::Start.
    if request.navigation.is_some()
        || (request.destination == RequestDestination::kDocument && request.fetch.is_none())
    {
        SetHeader(headers, "Accept", FRAME_ACCEPT_HEADER_VALUE);
        return;
    }
    // network_utils.cc:58-94 SetAcceptHeader / GetAcceptHeaderForDestination:
    // a style destination always takes its value; the others keep a
    // script-supplied Accept (XHR, fetch).
    match request.destination {
        RequestDestination::kStyleSheet => SetHeader(headers, "Accept", STYLESHEET_ACCEPT_HEADER),
        RequestDestination::kImage => SetHeaderIfMissing(headers, "Accept", IMAGE_ACCEPT_HEADER),
        _ => SetHeaderIfMissing(headers, "Accept", DEFAULT_ACCEPT_HEADER_VALUE),
    }
}
