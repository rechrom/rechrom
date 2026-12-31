//! Document-scoped style operations. Queries borrow the current CSSOM,
//! selector and font state. New documents never reuse an old DOM.
use super::*;
use crate::mutation::StyleMutation;
use foundation::LifecycleInvalidation;

/// Operations exposed by a document style engine to its embedder.
// Kept: the embedder can supply a different engine for each Page.
pub trait IStyleEngine: 'static {
    fn for_document(&self, owner: &DOM) -> Self
    where
        Self: Sized;
    fn SerializationStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError>;
    fn ReplacementStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::ReplacementStyleOperation,
    ) -> Result<cssom::editing_style::ReplacementStyleResult, cssom::editing_style::EditingStyleError>;
    fn Apply(&mut self, document: &mut DOM, mutation: StyleMutation<'_>) -> LifecycleInvalidation;
    fn Update(
        &mut self,
        document: &mut DOM,
    ) -> Result<crate::StyleUpdateResult, DocumentStyleError>;
    fn UpdateForElement(
        &mut self,
        document: &mut DOM,
        element: dom::Element,
    ) -> Result<(), DocumentStyleError>;
    fn Query(&self) -> crate::queries::StyleQuery<'_>;
    fn StyleForScrollbarPart(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
        part: foundation::scrollbar_part::ScrollbarPart,
        scrollbar: foundation::scrollbar_part::ScrollbarPartStyleState,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError>;
    fn StyleForScrollCorner(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError>;
    fn TakeFontMetricsPending(&mut self) -> bool;
    fn TakePendingAnimationUpdate(&mut self) -> animation::CSSAnimationUpdate;
    #[cfg(feature = "inspector")]
    fn InspectorRulesForElement(
        &mut self,
        document: &Document,
        index: usize,
    ) -> Result<
        Vec<(
            String,
            Vec<cssom::CSSDeclaration>,
            Option<(u64, [u32; 4], String)>,
        )>,
        DocumentStyleError,
    >;
}

impl IStyleEngine for DocumentStyleEngine {
    fn for_document(&self, owner: &DOM) -> Self {
        Self::new(
            owner,
            StyleComponents {
                fonts: self.font_selector.Components().clone(),
                style_sheets: self.style_sheets.clone(),
                invalidation: self.invalidation.clone(),
                recalc: self.recalc.clone(),
                resolver: self.resolver.clone(),
                matching: self.matching.clone(),
            },
        )
    }
    fn SerializationStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError> {
        crate::editing_style::QuerySerializationEditingStyle(self, document, operation, None)
    }
    fn ReplacementStyle(
        &mut self,
        document: &dom::Document,
        operation: cssom::editing_style::ReplacementStyleOperation,
    ) -> Result<cssom::editing_style::ReplacementStyleResult, cssom::editing_style::EditingStyleError>
    {
        crate::editing_style::QueryReplacementEditingStyle(self, document, operation, None)
    }
    #[inline]
    fn Apply(&mut self, document: &mut DOM, mutation: StyleMutation<'_>) -> LifecycleInvalidation {
        DocumentStyleEngine::Apply(self, document, mutation)
    }
    #[inline]
    fn Update(
        &mut self,
        document: &mut DOM,
    ) -> Result<crate::StyleUpdateResult, DocumentStyleError> {
        DocumentStyleEngine::Update(self, document)
    }
    #[inline]
    fn UpdateForElement(
        &mut self,
        document: &mut DOM,
        element: dom::Element,
    ) -> Result<(), DocumentStyleError> {
        DocumentStyleEngine::UpdateForElement(self, document, element)
    }
    #[inline]
    fn Query(&self) -> crate::queries::StyleQuery<'_> {
        DocumentStyleEngine::Query(self)
    }
    #[inline]
    fn StyleForScrollbarPart(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
        part: foundation::scrollbar_part::ScrollbarPart,
        scrollbar: foundation::scrollbar_part::ScrollbarPartStyleState,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        DocumentStyleEngine::StyleForScrollbarPart(self, document, source_node_id, part, scrollbar)
    }
    #[inline]
    fn StyleForScrollCorner(
        &mut self,
        document: &mut DOM,
        source_node_id: u64,
    ) -> Result<Option<Persistent<ComputedStyle>>, DocumentStyleError> {
        DocumentStyleEngine::StyleForScrollCorner(self, document, source_node_id)
    }
    #[inline]
    fn TakeFontMetricsPending(&mut self) -> bool {
        DocumentStyleEngine::TakeFontMetricsPending(self)
    }
    #[inline]
    fn TakePendingAnimationUpdate(&mut self) -> animation::CSSAnimationUpdate {
        DocumentStyleEngine::TakePendingAnimationUpdate(self)
    }
    #[cfg(feature = "inspector")]
    #[inline]
    fn InspectorRulesForElement(
        &mut self,
        document: &Document,
        index: usize,
    ) -> Result<
        Vec<(
            String,
            Vec<cssom::CSSDeclaration>,
            Option<(u64, [u32; 4], String)>,
        )>,
        DocumentStyleError,
    > {
        DocumentStyleEngine::InspectorRulesForElement(self, document, index)
    }
}
