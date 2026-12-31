#![allow(non_snake_case, non_camel_case_types)]
//! Document loading: navigation lifecycle and commit decisions
//! (core/loader/document_loader.cc), response and body handling, and the
//! resident parser feeding the DOM (boundary 1). The document-side resource
//! clients (stylesheets, images, fonts, module scripts) live in the assembly
//! crate `document_resources`; Page owns script execution, render readiness,
//! layout and frame scheduling.

pub use loader_document::{document_loader_with_parser, DocumentLoader};
pub use loader_document_base::{
    document_load_timing, DocumentLoadBudget, DocumentLoadProgress, DocumentLoadTiming,
    DocumentLoaderNavigationState, DocumentLoaderStatus, DocumentParserDriver, HistoryCommitType,
    IDocumentLoaderEngine, InitialScrollState, SameDocumentCommit, SameDocumentCommitNotification,
    SameDocumentCommitStage, SameDocumentNavigationFacts, SameDocumentNavigationParams,
    SameDocumentNavigationType, StaticDocumentCommit, StaticDocumentWindowChoice,
    StaticDocumentWindowDisposition, StaticDocumentWindowReuseFacts, UserNavigationInvolvement,
};

/// Frame assembly selects the built-in HTML and optional XML parser once.
/// The implementation receives the same explicit parser argument as an embedder.
pub fn default_document_loader_engine(
    resources: std::rc::Rc<dyn loader_fetch_base::IResourceFetchEngine>,
) -> Box<dyn IDocumentLoaderEngine> {
    document_loader_with_parser(
        resources,
        std::rc::Rc::new(html_parser::document_parser::DocumentParserEngine::default()),
    )
}

mod import_map;
mod resource_loader;
mod text_decode;
mod url_reference;

pub use resource_loader::{
    AwaitResource, LoadResponse, RequireResponse, ResourceLoadResult, ResourceLoadStatus,
    ResourceLoader, StartResource,
};
pub use text_decode::DecodeText;
pub use url_reference::{RebaseCSSURLs, ResolveCSSURLs, ResolveURLUTF16, ResolveUrl};

pub fn ParseImportMap(
    source: &[u8],
) -> Result<std::collections::HashMap<Vec<u8>, Vec<u8>>, &'static str> {
    import_map::JSONCursor::new(source).ParseImportMap()
}
pub fn ResolveModuleReference(base: &[u8], reference: &[u8]) -> Vec<u8> {
    import_map::ResolveReferenceBytes(base, reference)
}

#[cfg(test)]
fn standalone(
    loader: std::rc::Rc<std::cell::RefCell<dyn loader_network::URLLoader>>,
) -> DocumentLoader {
    DocumentLoader::WithParserEngine(
        crate::fetch::resource_fetch_engine_with_transport(loader, String::new()),
        std::rc::Rc::new(html_parser::document_parser::DocumentParserEngine::default()),
    )
}

#[cfg(test)]
mod loading_tests;

#[cfg(test)]
mod streaming_tests;

pub use loader_network::fetch_policy::{
    DeriveRawLocalNetworkClientSecurityState, RawFetchAddressSpace, RawFetchAddressSpaceOverrides,
    RawFetchContentSettingsClient, RawFetchFrameSecurity, RawFetchFrameSettings,
    RawFetchLocalNetworkAccessPolicy, RawFetchSecurityContext, RawKeepaliveRedirectFrame,
    RawLocalNetworkAccessEffect, RawLocalNetworkClientSecurityState,
    RawLocalNetworkDocumentPermissions, RawLocalNetworkPermission,
    RawLocalNetworkPermissionContinuation, RawLocalNetworkPermissionController,
    RawLocalNetworkPermissionPrompt, RawLocalNetworkPermissionResult,
    RawLocalNetworkPermissionStatus, RawLocalNetworkRequestPolicy, RawMixedContentEffect,
    RawMixedContentRequest,
};

pub mod font_resource;
