#![allow(non_snake_case)]

//! ResourceFetcher's resource timing (platform/loader/fetch/
//! resource_fetcher.cc at 6c1d401fcca5e1b0030563a90c2f2bba168e0c15):
//! StorePerformanceTimingInitiatorInformation (1832-1844) records each
//! started load's start time and initiator type, and HandleLoaderFinish /
//! HandleLoaderError (2628-2633, 2690-2700) hand the finished load to
//! PopulateAndAddResourceTimingInfo (3246-3293), which reports it to the
//! fetcher's FetchContext (Context().AddResourceTiming).

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    time::Instant,
};

use loader_network_base::{RequestDestination, URLRequest};

/// mojom::blink::ResourceTimingInfo's members this embedding reports: the
/// entry name (the request's initial URL), the fetch start and the response
/// end.
#[derive(Clone, Debug)]
pub struct ResourceTimingInfo {
    pub name: String,
    pub start_time: Instant,
    pub response_end: Instant,
    /// ResourceResponse::HttpStatusCode, MimeType and EncodedBodyLength
    /// (resource_fetcher.cc PopulateAndAddResourceTimingInfo: the timing
    /// info takes the final response); 0 / empty for a failed load.
    pub response_status: u16,
    pub content_type: String,
    pub encoded_body_size: u64,
}

/// FetchContext::AddResourceTiming (fetch_context.h): the Document's
/// FrameFetchContext reports a finished load to its Window's Performance
/// (frame_fetch_context.cc:503-517).
// Kept: FetchContext::AddResourceTiming, impl in browser
pub trait ResourceTimingContext {
    fn AddResourceTiming(&self, info: ResourceTimingInfo, initiator_type: &str);
}

/// The fetcher's FetchContext slot for resource timing: the context the
/// Document's frame installed, cleared with the fetch context
/// (ResourceFetcher::ClearContext: a detached fetcher reports nothing,
/// frame_fetch_context.cc:506-510).
#[derive(Default)]
pub(crate) struct ResourceTimingReporter {
    context: RefCell<Option<Rc<dyn ResourceTimingContext>>>,
}

impl ResourceTimingReporter {
    pub(crate) fn SetContext(&self, context: Option<Rc<dyn ResourceTimingContext>>) {
        *self.context.borrow_mut() = context;
    }
}

/// ResourceFetcher::PendingResourceTimingInfo (resource_fetcher.h): the
/// start time and initiator type stored when the load started.
pub(crate) struct PendingResourceTimingInfo {
    start_time: Instant,
    initiator_type: &'static str,
    reporter: Weak<ResourceTimingReporter>,
}

/// The FetchInitiatorInfo name of a document subresource request: the
/// element or CSS client that issues each destination (ImageLoader "img",
/// HTMLLinkElement / LinkLoader "link", ScriptLoader "script", CSS font
/// faces "css", media "video", TextTrack "track";
/// fetch_initiator_type_names.json5). Navigations (reported by
/// DocumentLoader), fetch() and XMLHttpRequest (reported by their own
/// loaders) and reports take no entry here.
fn InitiatorTypeFor(request: &URLRequest) -> Option<&'static str> {
    Some(match request.destination {
        RequestDestination::kImage => "img",
        RequestDestination::kStyleSheet => "link",
        RequestDestination::kScript => "script",
        RequestDestination::kFont => "css",
        RequestDestination::kVideo => "video",
        RequestDestination::kTrack => "track",
        RequestDestination::kDocument | RequestDestination::kFetch | RequestDestination::kReport => {
            return None
        }
    })
}

impl PendingResourceTimingInfo {
    /// ResourceFetcher::StorePerformanceTimingInitiatorInformation
    /// (resource_fetcher.cc:1832-1844), at the request's start.
    pub(crate) fn Store(
        reporter: &Rc<ResourceTimingReporter>,
        request: &URLRequest,
    ) -> Option<Self> {
        Some(Self {
            start_time: Instant::now(),
            initiator_type: InitiatorTypeFor(request)?,
            reporter: Rc::downgrade(reporter),
        })
    }

    /// ResourceFetcher::PopulateAndAddResourceTimingInfo
    /// (resource_fetcher.cc:3246-3293): the entry named by the request's
    /// initial URL, from the stored start to `response_end`, reported to
    /// the fetcher's FetchContext. A failed load reports only for an HTTP(S)
    /// URL (HandleLoaderError, resource_fetcher.cc:2692-2700).
    pub(crate) fn PopulateAndAdd(
        self,
        request: &URLRequest,
        response_end: Instant,
        failed: bool,
        response: Option<(u16, String, u64)>,
    ) {
        if failed && !(request.url.starts_with("http://") || request.url.starts_with("https://")) {
            return;
        }
        let Some(reporter) = self.reporter.upgrade() else {
            return;
        };
        let context = reporter.context.borrow().clone();
        if let Some(context) = context {
            context.AddResourceTiming(
                ResourceTimingInfo {
                    name: request.url.clone(),
                    start_time: self.start_time,
                    response_end,
                    response_status: response.as_ref().map_or(0, |r| r.0),
                    content_type: response.as_ref().map_or_else(String::new, |r| r.1.clone()),
                    encoded_body_size: response.as_ref().map_or(0, |r| r.2),
                },
                self.initiator_type,
            );
        }
    }
}
