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
mod fetch_context;
pub mod font_resource;
mod import_map;
mod url_reference;

pub use loader_frame as frame_loader;
pub use loader_page::{
    page_decode_engine, page_resource_fetch_engine, BrowserLoader, IPageLoaderEngine,
    PageLoadServices, PageLoading,
};

/// platform/loader/fetch as the embedding and its resource clients name it:
/// ResourceFetcher, its resources, decode jobs and the XHR transport.
pub mod fetch;

/// services/network and net as the embedding names them: URL requests and
/// loaders, fetch security policy, content disposition and the cookie store
/// (net/cookies, RestrictedCookieManager).
pub mod network {
    pub use loader_network::http_transport::{HTTPTransport, NetworkTransport};
    pub use loader_network::websocket::WebSocketTransport;
    pub use loader_network::{
        cookies, cors, fetch_policy, net_filename, websocket, DecodeStaticDataURL,
        DefaultURLLoader, DefaultURLLoaderOptions, FetchCredentialsMode,
        FetchKeepaliveMetricsSnapshot, FetchMode, FetchOrigin, FetchRedirectMode,
        NetworkFetchOptions, RedirectInfo, ReferrerPolicy, RequestDefer, RequestDestination,
        ResourceLoadPriority, ScriptType, URLLoadEvent, URLLoadOperation, URLLoader, URLRequest,
        URLResponse, URLResponseHead, URLStreamOperation, URLWakeCallback, PRODUCT_MAJOR_VERSION,
        PRODUCT_VERSION,
    };
}
pub use document_loader::{
    default_document_loader_engine, document_loader_with_parser, DocumentParserDriver,
    IDocumentLoaderEngine,
};
pub use frame_loader::{
    default_loader_engine, loader_engine_with_document, DecodeJavaScriptURL, FrameAttachmentEngine,
    FrameLoader, FrameLoaderQueries, FrameLoaderQuery, IFrameAttachmentEngine, IFrameLoaderEngine,
    ILoaderEngine, LocalFrameClient, ProvisionalFrameOwner, ProvisionalNavigation,
};
pub use loader_document_base::{HistoryReferrerPolicy, LoaderReferrerPolicy};
pub use loader_engine::{
    ChildNavigationDocumentInputs, CreateChildFrameDocument, CreateNavigationDocument,
    FrameCredentialless, LoaderEngine,
};
pub use loader_engine_base::{
    ChildFrameOwner, ImageDownloadId, ImageDownloadResult, LoaderCommitReason, LoaderCommitRequest,
    LoaderCommittedDocument, LoaderDocumentLifecycle, LoaderDocumentLifecycleState,
    LoaderDocumentOwners, LoaderDocumentPipeline, LoaderDocumentServices,
    LoaderDocumentWindowInstallation, LoaderEffect, LoaderMutation, LoaderParserServices,
    LoaderResourceCompletionScope, LoaderResourceReport, LoaderScriptExecutor, LoaderStatus,
    LoaderUpdate, ModuleTaskClient, NavigationDocument, ParserServices, ScriptExecutor, ScriptHost,
};
pub use loader_frame::{
    ChildFrameNavigation, HistoryItemRequest, RestoreChildFrameNavigation, RestoreHistoryRequest,
};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod fetch_tests;
#[cfg(test)]
mod loading_tests;
#[cfg(test)]
mod streaming_tests;
