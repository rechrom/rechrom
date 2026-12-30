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

/// FrameAcceptHeaderValue and ImageAcceptHeader in Chromium order. The
/// profile supplies codec MIME types once. SVG has its own document decoder.
pub(crate) struct AcceptHeaders {
    frame: String,
    image: String,
}

impl AcceptHeaders {
    pub(crate) fn new(types: &[&str]) -> Self {
        let mut frame = String::from("text/html,application/xhtml+xml,application/xml;q=0.9,");
        let mut image = String::new();
        for mime in ["image/avif", "image/webp", "image/apng"] {
            if types.contains(&mime) {
                frame.push_str(mime);
                frame.push(',');
                image.push_str(mime);
                image.push(',');
            }
        }
        frame.push_str("*/*;q=0.8");
        if foundation::WEB_MODULES.svg.is_some() {
            image.push_str("image/svg+xml,");
        }
        if !types.is_empty() {
            image.push_str("image/*,");
        }
        image.push_str("*/*;q=0.8");
        Self { frame, image }
    }
}

// network_utils.cc:21.
const STYLESHEET_ACCEPT_HEADER: &str = "text/css,*/*;q=0.1";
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
pub(crate) fn SetAcceptHeader(
    request: &URLRequest,
    headers: &mut Vec<(String, String)>,
    accept: &AcceptHeaders,
) {
    // A document load is a frame navigation (browser- or renderer-initiated,
    // main frame or iframe): NavigationURLLoaderImpl::Start.
    if request.navigation.is_some()
        || (request.destination == RequestDestination::kDocument && request.fetch.is_none())
    {
        SetHeader(headers, "Accept", &accept.frame);
        return;
    }
    // network_utils.cc:58-94 SetAcceptHeader / GetAcceptHeaderForDestination:
    // a style destination always takes its value; the others keep a
    // script-supplied Accept (XHR, fetch).
    match request.destination {
        RequestDestination::kStyleSheet => SetHeader(headers, "Accept", STYLESHEET_ACCEPT_HEADER),
        RequestDestination::kImage => SetHeaderIfMissing(headers, "Accept", &accept.image),
        _ => SetHeaderIfMissing(headers, "Accept", DEFAULT_ACCEPT_HEADER_VALUE),
    }
}
