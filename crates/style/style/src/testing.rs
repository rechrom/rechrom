//! Test-only access to the engine with explicit media values and
//! user-agent sheets. Attached frames use IStyleEngine. Stack-owned documents
//! use RecalcStyleForDocument with the same recalculation path.
#![allow(non_snake_case)]

use crate::document_style_engine::{DocumentStyleEngine, DocumentStyleError};
use crate::media_queries::container_query_evaluation::ContainerState;
use crate::media_queries::MediaValuesCachedData;
use crate::resolver::style_builder::ColorSchemeSettings;
use dom::{style_state::StyleUpdateImpact, DOM};

pub use crate::document_style_engine::UserAgentStyleSheetInput;

pub trait StyleEngineTesting {
    fn UpdateWith<'a>(
        &mut self,
        owner: &mut DOM,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError>;
    fn EnsureComputedStyle<'a>(
        &mut self,
        owner: &mut DOM,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        node: usize,
    ) -> Result<(), DocumentStyleError>;
    fn Diagnostics(&self) -> &[DocumentStyleError];
    fn PropertyRegistry(&self) -> &crate::property_registry::PropertyRegistry;
    fn RegisterProperty(
        &mut self,
        owner: &mut DOM,
        name: foundation::AtomicString,
        registration: crate::property_registry::PropertyRegistration,
    ) -> Result<(), DocumentStyleError>;
    fn SetColorSchemeSettings(
        &mut self,
        owner: &mut DOM,
        settings: ColorSchemeSettings,
    ) -> Result<(), DocumentStyleError>;
    fn SetContainerState(
        &mut self,
        owner: &mut DOM,
        node: usize,
        state: Option<ContainerState>,
    ) -> Result<bool, DocumentStyleError>;
}

impl StyleEngineTesting for DocumentStyleEngine {
    fn UpdateWith<'a>(
        &mut self,
        owner: &mut DOM,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        DocumentStyleEngine::UpdateWith(self, owner, media, ua)
    }
    fn EnsureComputedStyle<'a>(
        &mut self,
        owner: &mut DOM,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        node: usize,
    ) -> Result<(), DocumentStyleError> {
        DocumentStyleEngine::EnsureComputedStyle(self, owner.GetDocumentMut(), media, ua, node)
    }
    fn Diagnostics(&self) -> &[DocumentStyleError] {
        self.Query().Diagnostics()
    }
    fn PropertyRegistry(&self) -> &crate::property_registry::PropertyRegistry {
        self.Query().PropertyRegistry()
    }
    fn RegisterProperty(
        &mut self,
        owner: &mut DOM,
        name: foundation::AtomicString,
        registration: crate::property_registry::PropertyRegistration,
    ) -> Result<(), DocumentStyleError> {
        DocumentStyleEngine::RegisterProperty(self, owner, name, registration)
    }
    fn SetColorSchemeSettings(
        &mut self,
        owner: &mut DOM,
        settings: ColorSchemeSettings,
    ) -> Result<(), DocumentStyleError> {
        DocumentStyleEngine::SetColorSchemeSettings(self, owner, settings)
    }
    fn SetContainerState(
        &mut self,
        owner: &mut DOM,
        node: usize,
        state: Option<ContainerState>,
    ) -> Result<bool, DocumentStyleError> {
        DocumentStyleEngine::SetContainerState(self, owner, node, state)
    }
}
