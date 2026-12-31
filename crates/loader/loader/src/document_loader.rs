#![allow(non_snake_case, non_camel_case_types)]
//! Document loading: navigation lifecycle and commit decisions
//! (core/loader/document_loader.cc), response and body handling, and the
//! resident parser feeding the DOM (boundary 1). The document-side resource
//! clients (stylesheets, images, fonts, module scripts) live in the assembly
//! crate `document_resources`; Page owns script execution, render readiness,
//! layout and frame scheduling.

pub use ::document_loader::{document_loader_with_parser, DocumentLoader};
pub use document_state::{
    document_load_timing, DocumentLoadBudget, DocumentLoadProgress, DocumentLoadTiming,
    DocumentLoaderNavigationState, DocumentLoaderStatus, DocumentParserDriver, HistoryCommitType,
    IDocumentLoaderEngine, InitialScrollState, SameDocumentCommit, SameDocumentCommitNotification,
    SameDocumentCommitStage, SameDocumentNavigationFacts, SameDocumentNavigationParams,
    SameDocumentNavigationType, StaticDocumentCommit, StaticDocumentWindowChoice,
    StaticDocumentWindowDisposition, StaticDocumentWindowReuseFacts, UserNavigationInvolvement,
};

pub use crate::font_resource;
pub use document_fetch::{
    ParseImportMap, RebaseCSSURLs, ResolveCSSURLs, ResolveModuleReference, ResolveURLUTF16, ResolveUrl,
};
pub use resources::{
    AwaitResource, LoadResponse, RequireResponse, ResourceLoadResult, ResourceLoadStatus,
    ResourceLoader, StartResource,
};
pub use frame::default_document_loader_engine;

/// Whole text subresources share the document decoder's label and BOM policy.
pub fn DecodeText(response: &transport::URLResponse) -> std::io::Result<String> {
    html_parser::DecodeTextResource(&response.text_encoding, &response.body)
}

#[cfg(test)]
pub(crate) fn standalone(
    loader: std::rc::Rc<std::cell::RefCell<dyn transport::URLLoader>>,
) -> DocumentLoader {
    DocumentLoader::WithParserEngine(
        crate::fetch::resource_fetch_engine_with_transport(loader, String::new()),
        std::rc::Rc::new(html_parser::document_parser::DocumentParserEngine::default()),
    )
}

pub use transport::fetch_policy::{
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
