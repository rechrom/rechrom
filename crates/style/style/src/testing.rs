//! Stack-owned fixtures exercise individual phases with explicit media and
//! sheets. Browser, isolated image and editing lifecycles use IStyleEngine.
#![allow(non_snake_case)]

use crate::document_style_engine::{DocumentStyleEngine, DocumentStyleError};
use crate::media_queries::container_query_evaluation::ContainerState;
use crate::media_queries::MediaValuesCachedData;
use crate::resolver::style_builder::ColorSchemeSettings;
use style_contracts::{style_state::StyleUpdateImpact, style_document::StyleDocument};

pub use crate::document_style_engine::UserAgentStyleSheetInput;

pub trait StyleEngineTesting {
    fn for_document(
        unicode: std::rc::Rc<dyn foundation::unicode::IUnicodeProvider>,
        owner: &StyleDocument,
        inputs: std::rc::Rc<crate::embedder::StyleEnvironment>,
        components: crate::embedder::StyleComponents,
    ) -> Self where Self: Sized;
    fn for_document_with_fonts(
        unicode: std::rc::Rc<dyn foundation::unicode::IUnicodeProvider>,
        owner: &StyleDocument,
        inputs: std::rc::Rc<crate::embedder::StyleEnvironment>,
        metrics: std::rc::Rc<dyn crate::embedder::IFontMetricsEngine>,
        measurement: std::rc::Rc<dyn crate::embedder::ITextMeasurementEngine>,
    ) -> Self where Self: Sized;
    fn RecalcStyleForDocument(
        &mut self,
        document: &mut StyleDocument,
    ) -> Result<StyleUpdateImpact, DocumentStyleError>;
    fn UpdateWith<'a>(
        &mut self,
        owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError>;
    fn EnsureComputedStyle<'a>(
        &mut self,
        owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        node: usize,
    ) -> Result<(), DocumentStyleError>;
    fn Diagnostics(&self) -> &[DocumentStyleError];
    fn PropertyRegistry(&self) -> &crate::property_registry::PropertyRegistry;
    fn RegisterProperty(
        &mut self,
        owner: &mut StyleDocument,
        name: foundation::AtomicString,
        registration: crate::property_registry::PropertyRegistration,
    ) -> Result<(), DocumentStyleError>;
    fn SetColorSchemeSettings(
        &mut self,
        owner: &mut StyleDocument,
        settings: ColorSchemeSettings,
    ) -> Result<(), DocumentStyleError>;
    fn SetContainerState(
        &mut self,
        owner: &mut StyleDocument,
        node: usize,
        state: Option<ContainerState>,
    ) -> Result<bool, DocumentStyleError>;
}

impl StyleEngineTesting for DocumentStyleEngine {
    fn for_document(
        unicode: std::rc::Rc<dyn foundation::unicode::IUnicodeProvider>,
        owner: &StyleDocument,
        inputs: std::rc::Rc<crate::embedder::StyleEnvironment>,
        components: crate::embedder::StyleComponents,
    ) -> Self {
        Self::build(owner, inputs, components, None, None, None, unicode)
    }
    fn for_document_with_fonts(
        unicode: std::rc::Rc<dyn foundation::unicode::IUnicodeProvider>,
        owner: &StyleDocument,
        inputs: std::rc::Rc<crate::embedder::StyleEnvironment>,
        metrics: std::rc::Rc<dyn crate::embedder::IFontMetricsEngine>,
        measurement: std::rc::Rc<dyn crate::embedder::ITextMeasurementEngine>,
    ) -> Self {
        Self::build(owner, inputs, Default::default(), Some(metrics), Some(measurement), None, unicode)
    }
    fn RecalcStyleForDocument(
        &mut self,
        document: &mut StyleDocument,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        self.RecalcStyleForDocument(document)
    }
    fn UpdateWith<'a>(
        &mut self,
        owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
    ) -> Result<StyleUpdateImpact, DocumentStyleError> {
        DocumentStyleEngine::UpdateWith(self, owner, media, ua)
    }
    fn EnsureComputedStyle<'a>(
        &mut self,
        owner: &mut StyleDocument,
        media: &MediaValuesCachedData,
        ua: impl Into<UserAgentStyleSheetInput<'a>>,
        node: usize,
    ) -> Result<(), DocumentStyleError> {
        DocumentStyleEngine::EnsureComputedStyle(self, owner, media, ua, node)
    }
    fn Diagnostics(&self) -> &[DocumentStyleError] {
        self.Query().Diagnostics()
    }
    fn PropertyRegistry(&self) -> &crate::property_registry::PropertyRegistry {
        self.Query().PropertyRegistry()
    }
    fn RegisterProperty(
        &mut self,
        owner: &mut StyleDocument,
        name: foundation::AtomicString,
        registration: crate::property_registry::PropertyRegistration,
    ) -> Result<(), DocumentStyleError> {
        DocumentStyleEngine::RegisterProperty(self, owner, name, registration)
    }
    fn SetColorSchemeSettings(
        &mut self,
        owner: &mut StyleDocument,
        settings: ColorSchemeSettings,
    ) -> Result<(), DocumentStyleError> {
        DocumentStyleEngine::SetColorSchemeSettings(self, owner, settings)
    }
    fn SetContainerState(
        &mut self,
        owner: &mut StyleDocument,
        node: usize,
        state: Option<ContainerState>,
    ) -> Result<bool, DocumentStyleError> {
        DocumentStyleEngine::SetContainerState(self, owner, node, state)
    }
}
