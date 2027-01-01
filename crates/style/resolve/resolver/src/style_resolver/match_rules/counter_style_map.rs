// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: core/css/counter_style_map.cc:70-138. One map per active author
// collection. The collection and computed list types root the same GC values.
use super::*;
use foundation::{MakeGarbageCollected, Member};
use layout_style::style::{
    counter_style::CounterStyle,
    list_style_type_data::{ListStyleType, ListStyleTypeData},
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct CounterStyleMap {
    styles: HashMap<AtomicString, Persistent<CounterStyle>>,
}

impl CounterStyleMap {
    pub(super) fn new(inputs: &[ActiveStyleSheetRuleSet], layers: &CascadeLayerMap) -> Self {
        let mut rules = HashMap::new();
        for entry in inputs
            .iter()
            .flat_map(|input| input.rule_set.CounterStyleRules())
        {
            let name = &entry.value.name;
            if let Some((previous, _)) = rules.get(name) {
                if layers
                    .CompareLayerOrder(*previous, entry.layer.as_ref())
                    .is_gt()
                {
                    continue;
                }
            }
            if let Some(style) = entry.value.CreateCounterStyle() {
                rules.insert(name.clone(), (entry.layer.as_ref(), style));
            }
        }
        Self {
            styles: rules
                .into_iter()
                .map(|(name, (_, style))| (name, Persistent::from_ptr(MakeGarbageCollected(style))))
                .collect(),
        }
    }
}

impl StyleResolver<'_, '_> {
    // The typed TreeScope in style_values is opaque. Resolve the name while
    // the element's TreeScope and active sheets are available. Inherited
    // values retain their original binding, including across a shadow host.
    pub(in crate::style_resolver) fn ResolveCounterStyle(&self, state: &mut StyleResolverState) {
        let pointer = state.builder.ListStyleType().Get();
        let Some(kind) = (unsafe { pointer.as_ref() }) else {
            return;
        };
        if !kind.IsOverridableCounterStyle()
            || state
                .parent
                .as_ref()
                .is_some_and(|parent| StyleRef(parent).ListStyleType().Get() == pointer)
        {
            return;
        }
        let name = kind.GetCounterStyleName();
        let mut scope = Some(self.TreeScopeOf(state.element));
        let mut counter = std::ptr::null_mut();
        while let Some(root) = scope {
            if let Some(collection) = self.ScopedRuleCollectionFor(root) {
                if let Some(style) = collection.counter_styles.styles.get(name) {
                    counter = style.Get();
                    break;
                }
            }
            scope = self.ParentTreeScope(root);
        }
        if counter != kind.CounterStyleReference() {
            let bound = ListStyleTypeData::new(
                ListStyleType::kCounterStyle,
                name.clone(),
                kind.GetTreeScope(),
                counter,
            );
            state
                .builder
                .SetListStyleType(&Member::from_ptr(MakeGarbageCollected(bound)));
        }
    }
}
