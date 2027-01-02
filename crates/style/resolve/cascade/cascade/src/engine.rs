// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! One resolver's declaration application service. The resolver owns the
//! match result, prepared builder, retries and publication across passes.
//! cpp: style_cascade.cc:284-339 and style_resolver.cc:1958-2095.
use crate::style_cascade::{ActiveInterpolationsMap, CascadeFallback, DocumentScope, StyleCascade};
use crate::cascade_filter::CascadeFilter;
use crate::cascade_origin::CascadeOrigin;
use crate::cascade_priority::CascadePriority;
use crate::css_property_name::CSSPropertyName;
use crate::match_result::{MatchResult, MatchedPropertiesData, TreeScope};
use crate::properties::css_property::CSSProperty;
use crate::style_resolver_state::StyleResolverState;
use layout_style::style::computed_style::ComputedStyleBuilder;
use layout_style::style::computed_style_constants::PseudoId;
use std::cell::RefMut;
use std::rc::Rc;
use style_parser::css_property_value_set::{
    CSSPropertyValueSetRuleHandle, MutableCSSPropertyValueSet,
};
use style_parser::css_value::ValueRef;
use style_values::{CSSBitset, CSSPropertyID};

/// The same instance applies the full cascade, a single computed-value
/// declaration and the guarded inline fast path. Errors discard the result.
// Kept: Blink StyleCascade::Apply and StyleBuilder::ApplyProperty embedder boundary.
pub trait IStyleCascadeEngine {
    fn Apply(
        &self,
        context: &mut StyleCascadeContext<'_, '_>,
    ) -> Result<CascadeEffects, CascadeFallback>;
    fn ApplyInline(&self, context: &InlineStyleContext<'_, '_>) -> Result<(), CascadeFallback>;
    /// Pre-resolve a custom property's variables against the unmodified
    /// style in ComputeValue. None leaves the original declaration for Apply.
    fn ResolveSubstitutions(&self, request: &StyleValueRequest<'_, '_>) -> Option<ValueRef>;

    /// Opt in only if the resolver's existing cache key covers all reads.
    /// An implementation may, for example, depend on element identity.
    fn CanReuseMatchedProperties(&self) -> bool {
        false
    }

    fn DidDetach(&self, _document: style_contracts::Node) {}
}

/// Facts needed by the next pass, including animation base construction.
#[derive(Default)]
pub struct CascadeEffects {
    /// Leave false unless the state's tracked variable reads and writes
    /// account for every dependency of this pass.
    pub variable_dependencies_complete: bool,
    pub important_set: Option<CSSBitset>,
    pub inline_style_lost: bool,
}

/// Access to the one temporary builder. Drop the guard before delegating
/// to another implementation or asking the state to apply a property.
pub struct CascadeTarget<'a, 's>(pub(crate) &'a StyleResolverState<'s>);

impl CascadeTarget<'_, '_> {
    pub fn Element(&self) -> Option<(&style_contracts::style_document::StyleDocument, style_contracts::Element)> {
        let document = self.0.Document()?;
        Some((
            document,
            document.ElementHandle(self.0.GetElement().element?)?,
        ))
    }

    pub fn PseudoId(&self) -> PseudoId {
        self.0.GetPseudoId()
    }

    pub fn StyleBuilder(&self) -> RefMut<'_, ComputedStyleBuilder> {
        self.0.StyleBuilderMut()
    }
}

/// A single declaration for computed-value serialization. The caller owns
/// the temporary state and reads back the computed property after success.
pub struct StyleValueRequest<'a, 's> {
    pub target: CascadeTarget<'a, 's>,
    pub name: &'a CSSPropertyName,
    pub value: ValueRef,
    scope: Rc<dyn TreeScope>,
}

impl<'a, 's> StyleValueRequest<'a, 's> {
    pub fn new(
        state: &'a crate::style_resolver_state::StyleResolverState<'s>,
        name: &'a CSSPropertyName,
        value: ValueRef,
    ) -> Self {
        Self {
            target: CascadeTarget(state),
            name,
            value,
            scope: Rc::new(DocumentScope),
        }
    }

    /// Apply exactly one author declaration in the substitution tree scope.
    pub fn Apply(self, cascade: &dyn IStyleCascadeEngine) -> Result<(), CascadeFallback> {
        let Self {
            target,
            name,
            value,
            scope,
        } = self;
        let mut set = MutableCSSPropertyValueSet::new(target.0.GetParserMode());
        set.SetPropertyName(name, value, false);
        let set = CSSPropertyValueSetRuleHandle::FromMutable(set.IntoShared());
        let mut matched = MatchResult::default();
        matched.BeginAddingAuthorRulesForTreeScope(scope);
        let mut data = MatchedPropertiesData::default();
        data.origin = CascadeOrigin::kAuthor;
        matched.AddMatchedProperties(set, None, data);
        cascade.Apply(&mut StyleCascadeContext {
            target,
            matched: &mut matched,
            filter: CascadeFilter::new(),
            animations: None,
            transitions: None,
        })?;
        Ok(())
    }
}

/// One filtered pass. Only the built-in algorithm needs to move the matched
/// sets into StyleCascade. Other engines see the expanded declarations.
pub struct StyleCascadeContext<'a, 's> {
    pub target: CascadeTarget<'a, 's>,
    pub(crate) matched: &'a mut MatchResult,
    pub(crate) filter: CascadeFilter,
    pub(crate) animations: Option<&'a ActiveInterpolationsMap>,
    pub(crate) transitions: Option<&'a ActiveInterpolationsMap>,
}

impl StyleCascadeContext<'_, '_> {
    pub fn Accepts(&self, id: CSSPropertyID) -> bool {
        self.filter.Accepts(CSSProperty::Get(id))
    }

    pub fn ForEachDeclaration(
        &self,
        mut visit: impl FnMut(CascadePriority, CSSPropertyName, ValueRef),
    ) {
        let state = self.target.0;
        for (index, set) in self.matched.GetMatchedProperties().iter().enumerate() {
            state.ExpandCascade(set, index, &mut |priority, name| {
                let value =
                    state.PropertyValueAt(set.properties.as_ref(), priority.GetDeclarationIndex());
                visit(priority, name, value);
            });
        }
    }

    pub fn ForEachInterpolation(
        &self,
        mut visit: impl FnMut(CascadeOrigin, &CSSPropertyName, &[ValueRef]),
    ) {
        for (origin, map) in [
            (CascadeOrigin::kAnimation, self.animations),
            (CascadeOrigin::kTransition, self.transitions),
        ] {
            if let Some(map) = map {
                for (name, stack) in &map.entries {
                    visit(origin, name, &stack.values);
                }
            }
        }
    }
}

/// Only declarations admitted by CanApplyInlineStyleIncrementally.
pub struct InlineStyleContext<'a, 's> {
    pub target: CascadeTarget<'a, 's>,
    pub properties: &'a [(CSSPropertyName, ValueRef)],
}

impl InlineStyleContext<'_, '_> {
    /// StyleBuilder::ApplyProperty, including writing-direction mapping.
    pub fn ApplyProperty(&self, name: &CSSPropertyName, value: &ValueRef) {
        if !style_model::css_registry::CSS_REGISTRY.HasCanonical(name.Id()) {
            return;
        }
        let state = self.target.0;
        let logical = CSSProperty::Get(name.Id());
        let property = if logical.IsSurrogate() {
            state.SurrogateFor(logical, state.StyleBuilder().GetWritingDirection())
        } else {
            *logical
        };
        // style_resolver.cc:1958-2095. An inline declaration always
        // belongs to the subject's own tree.
        let scoped;
        let value = if value.IsScopedValue() {
            value
        } else {
            scoped = state.EnsureScopedValue(
                property.PropertyID(), value.clone(), state.InlineTreeScopeRoot(),
            );
            &scoped
        };
        state.ApplyPhysicalProperty(
            &CSSPropertyName::new(property.PropertyID()),
            &property,
            state,
            value,
        );
    }
}

pub use interpolation::{
    IInterpolationApplicationEngine, InterpolationApplicationEngine, InterpolationContext, InterpolationKind,
};
pub use substitution::{
    IVariableSubstitutionEngine, VariableSource, VariableSubstitution, VariableSubstitutionContext,
    VariableSubstitutionEngine,
};

pub struct StyleCascadeEngine {
    pub(crate) substitution: Box<dyn IVariableSubstitutionEngine>,
    pub(crate) interpolation: Box<dyn IInterpolationApplicationEngine>,
}

impl StyleCascadeEngine {
    pub fn new(
        substitution: Box<dyn IVariableSubstitutionEngine>,
        interpolation: Box<dyn IInterpolationApplicationEngine>,
    ) -> Self {
        Self { substitution, interpolation }
    }
}
impl Default for StyleCascadeEngine {
    fn default() -> Self {
        Self::new(Box::new(VariableSubstitutionEngine), Box::new(InterpolationApplicationEngine))
    }
}

impl IStyleCascadeEngine for StyleCascadeEngine {
    fn ResolveSubstitutions(&self, request: &StyleValueRequest<'_, '_>) -> Option<ValueRef> {
        StyleCascade::ResolveSubstitutionsForState(
            self,
            request.target.0,
            request.value.clone(),
            Some(request.scope.clone()),
            None,
        )
    }

    fn CanReuseMatchedProperties(&self) -> bool {
        self.substitution.CanReuseMatchedProperties() && self.interpolation.CanReuseMatchedProperties()
    }

    fn DidDetach(&self, document: style_contracts::Node) {
        self.interpolation.DidDetach(document);
        self.substitution.DidDetach(document);
    }

    fn Apply(
        &self,
        context: &mut StyleCascadeContext<'_, '_>,
    ) -> Result<CascadeEffects, CascadeFallback> {
        let result = std::mem::replace(context.matched, MatchResult::Unallocated());
        let mut cascade = StyleCascade::WithMatchResult(self, context.target.0, result);
        if let Some(map) = context.animations.filter(|map| !map.IsEmpty()) {
            cascade.AddInterpolations(map, CascadeOrigin::kAnimation);
        }
        if let Some(map) = context.transitions.filter(|map| !map.IsEmpty()) {
            cascade.AddInterpolations(map, CascadeOrigin::kTransition);
        }
        cascade.Apply(context.filter);
        let effects = CascadeEffects {
            variable_dependencies_complete: self.substitution.TracksVariableDependencies()
                && self.interpolation.TracksVariableDependencies(),
            inline_style_lost: cascade.InlineStyleLost(),
            important_set: cascade.ReleaseImportantSet(),
        };
        // Container query dependency flags travel back even on a fallback.
        *context.matched = cascade.TakeMatchResult();
        Ok(effects)
    }

    fn ApplyInline(&self, context: &InlineStyleContext<'_, '_>) -> Result<(), CascadeFallback> {
        for (name, value) in context.properties {
            context.ApplyProperty(name, value);
        }
        Ok(())
    }
}
