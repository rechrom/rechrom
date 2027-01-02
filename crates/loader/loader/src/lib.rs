#![allow(non_snake_case)]

//! Per-frame navigation and loading orchestration.
//!
//! FrameLoader binds an `ILoaderEngine` for the life of each frame. The
//! default `LoaderEngine` owns the current document loader, URL, script
//! scheduling state and completion policy. See crates/loader/README.md.
//!
//! The Loader names no script, binding or style package. The document's
//! parser pipeline (HTMLParserScriptRunner / ScriptRunner and the parser's
//! resource host) is created by the services of the committed document.
//! The Loader owns it as an opaque `LoaderDocumentPipeline` and
//! decides when it is pumped, polled and completed.

pub mod document_loader;
pub use document_fetch::font as font_resource;

pub use frame as frame_loader;
pub use html_parser::document_parser::{DocumentParserEngine, IDocumentParserEngine};
use decode_contracts::{DecodeServices, IDecodeEngine};
use decoder::DecodeEngine;
use fetcher::ResourceFetcher;
use resources::IResourceFetchEngine;

/// Return the initial request engine with its own cache and cancellation
/// membership. Page binds its document context at startup.
pub fn page_resource_fetch_engine() -> Box<dyn IResourceFetchEngine> {
    Box::new(ResourceFetcher::default())
}

/// Install selected codecs now and leave the open slots to the Page host.
pub fn page_decode_engine(services: DecodeServices) -> Box<dyn IDecodeEngine> {
    Box::new(DecodeEngine::new(services))
}

/// platform/loader/fetch as the embedding and its resource clients name it:
/// ResourceFetcher, its resources, decode jobs and the XHR transport.
pub mod fetch;

/// services/network and net as the embedding names them: URL requests and
/// loaders, fetch security policy, content disposition and the cookie store
/// (net/cookies, RestrictedCookieManager).
pub mod network {
    pub use transport::http_transport::{HTTPTransport, NetworkTransport};
    pub use transport::websocket::WebSocketTransport;
    pub use transport::{
        cookies, cors, fetch_policy, net_filename, websocket, DecodeStaticDataURL,
        BlobURLData, BlobURLLoaderFactory, DefaultURLLoader, DefaultURLLoaderOptions, FetchCredentialsMode,
        FetchKeepaliveMetricsSnapshot, FetchMode, FetchOrigin, FetchRedirectMode,
        NetworkFetchOptions, RedirectInfo, ReferrerPolicy, RequestDefer, RequestDestination,
        ResourceLoadPriority, ScriptType, URLLoadEvent, URLLoadOperation, URLLoader, URLRequest,
        URLResponse, URLResponseHead, URLStreamOperation, URLWakeCallback, PRODUCT_MAJOR_VERSION,
        PRODUCT_VERSION,
    };
}
pub use crate::document_loader::{
    default_document_loader_engine, document_loader_with_parser, DocumentParserDriver,
    IDocumentLoaderEngine,
};
pub use document_state::{HistoryReferrerPolicy, LoaderReferrerPolicy};
pub use frame::{
    ChildFrameNavigation, HistoryItemRequest, RestoreChildFrameNavigation, RestoreHistoryRequest,
};
pub use frame_loader::{
    default_loader_engine, loader_engine_with_document, DecodeJavaScriptURL, DecodedJavaScriptURL,
    FrameLoader, FrameLoaderQueries, FrameLoaderQuery, IFrameLoaderEngine,
    ILoaderEngine, LocalFrameClient, ProvisionalFrameOwner, ProvisionalNavigation,
};
pub use load_loop::{
    ChildNavigationDocumentInputs, CreateChildFrameDocument, CreateNavigationDocument,
    FrameCredentialless, LoaderEngine,
};
pub use loader_contracts::{
    ChildFrameOwner, ImageDownloadId, ImageDownloadResult, LoaderCommitReason, LoaderCommitRequest,
    LoaderCommittedDocument, LoaderDocumentLifecycle, LoaderDocumentLifecycleState,
    LoaderDocumentOwners, LoaderDocumentPipeline, LoaderDocumentServices,
    LoaderDocumentWindowInstallation, LoaderEffect, LoaderMutation, LoaderParserServices,
    LoaderResourceCompletionScope, LoaderResourceReport, LoaderScriptExecutor, LoaderStatus,
    LoaderUpdate, ModuleTaskClient, NavigationDocument, ParserServices, ScriptExecutor, ScriptHost,
};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod fetch_tests;
#[cfg(test)]
mod loading_tests;
#[cfg(test)]
mod streaming_tests;
