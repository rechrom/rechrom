// Copyright 2020 The Chromium Authors. All rights reserved.
// BSD-style license; see the LICENSE file.
// cpp: third_party/blink/renderer/core/css/resolver/cascade_resolver.h
// cpp: third_party/blink/renderer/core/css/resolver/cascade_resolver.cc
// The resolver of one StyleCascade::Apply: the cascade filter, the property
// flags it collected and the property currently locked for substitution.
// Cycle detection tracks the single locked property (the production cascade
// resolves one dependency chain at a time); function invocation and random
// value counters are not tracked yet and report zero.
#![allow(non_snake_case)]

use crate::cascade_filter::CascadeFilter;
use crate::cascade_origin::CascadeOrigin;
use crate::css_property_name::CSSPropertyName;
use crate::properties::css_property::{CSSProperty, Flags};
use crate::style_resolver_state::ResolverValue;
use style_values::CSSPropertyID;
use std::rc::Rc;

#[derive(Default)]
pub struct CascadeResolver {
    filter: CascadeFilter,
    flags: Flags,
    author_flags: Flags,
    rejected_flags: Flags,
    current: Option<CSSPropertyName>,
    // cpp: cascade_resolver.h:225-230 shorthand_cache_ (the last pending-substitution
    // shorthand value and its parsed longhands).
    shorthand_cache: Option<(Rc<ResolverValue>, Vec<(CSSPropertyID, Rc<ResolverValue>)>)>,
}

/// cpp: cascade_resolver.h:164-177 CascadeResolver::AutoLock. Restores the previously
/// locked property when the lock is released.
pub struct AutoLock(Option<CSSPropertyName>);

impl CascadeResolver {
    // cpp: cascade_resolver.h:48-49
    pub fn new(filter: CascadeFilter) -> Self {
        Self {
            filter,
            ..Default::default()
        }
    }
    pub fn Filter(&self) -> CascadeFilter {
        self.filter
    }
    // cpp: cascade_resolver.h:120-126 Rejects
    pub fn Rejects(&mut self, property: &CSSProperty) -> bool {
        if self.filter.Accepts(property) {
            false
        } else {
            self.rejected_flags |= property.GetFlags();
            true
        }
    }
    // cpp: cascade_resolver.h:130-134 CollectFlags
    pub fn CollectFlags(&mut self, property: &CSSProperty, origin: CascadeOrigin) {
        let flags = property.GetFlags();
        self.flags |= flags;
        if origin == CascadeOrigin::kAuthor {
            self.author_flags |= flags;
        }
    }
    pub fn Flags(&self) -> Flags {
        self.flags
    }
    pub fn AuthorFlags(&self) -> Flags {
        self.author_flags
    }
    pub fn RejectedFlags(&self) -> Flags {
        self.rejected_flags
    }
    // cpp: cascade_resolver.cc:31-39 DetectCycle
    pub fn DetectCycle(&mut self, node: &CSSPropertyName) -> bool {
        self.current.as_ref() == Some(node)
    }
    pub fn InCycle(&self) -> bool {
        false
    }
    pub fn Lock(&mut self, node: CSSPropertyName) -> AutoLock {
        AutoLock(self.current.replace(node))
    }
    pub fn Unlock(&mut self, lock: AutoLock) {
        self.current = lock.0
    }
    // cpp: cascade_resolver.cc:20-28. Animation-tainted variables may be
    // composed through other custom properties, but must not feed an
    // animation-affecting computed style property. `current` is
    // CascadeResolver::CurrentProperty(): the outer longhand lock is restored
    // after a re-entrant custom-property interpolation has populated the
    // retained variable owner.
    pub fn AllowSubstitution(&self, data: Option<&style_parser::css_values::CSSVariableData>) -> bool {
        if !data.is_some_and(|data| data.is_animation_tainted) {
            return true;
        }
        let Some(current) = self.current.as_ref() else {
            return true;
        };
        current.IsCustomProperty() || !CSSProperty::Get(current.Id()).IsAnimationProperty()
    }
    pub fn NextFunctionInvocationCount(&mut self) -> usize {
        0
    }
    pub fn FunctionInvocationCount(&self) -> usize {
        0
    }
    pub fn RandomValueCount(&self) -> usize {
        0
    }
    pub fn SetRandomValueCount(&mut self, _count: usize) {}
    pub fn CurrentPropertyName(&self) -> Option<CSSPropertyName> {
        self.current.clone()
    }
    pub fn ShorthandCacheValue(&self) -> Option<Rc<ResolverValue>> {
        self.shorthand_cache
            .as_ref()
            .map(|(value, _)| value.clone())
    }
    pub fn ShorthandCacheProperties(&self) -> Vec<(CSSPropertyID, Rc<ResolverValue>)> {
        self.shorthand_cache
            .as_ref()
            .map_or_else(Vec::new, |(_, properties)| properties.clone())
    }
    pub fn SetShorthandCache(
        &mut self,
        value: Rc<ResolverValue>,
        properties: Vec<(CSSPropertyID, Rc<ResolverValue>)>,
    ) {
        self.shorthand_cache = Some((value, properties));
    }
}
