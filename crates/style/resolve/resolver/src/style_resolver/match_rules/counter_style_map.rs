// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: core/css/counter_style_map.cc:70-195,254-282.
use super::*;
use foundation::MakeGarbageCollected;
use layout_style::style::counter_style::CounterStyle;
use std::collections::{HashMap, HashSet};
use style_sheets::style_rule_counter_style::StyleRuleCounterStyle;

pub(super) struct CounterStyleMap {
    styles: HashMap<AtomicString, Persistent<CounterStyle>>,
    ancestor: Option<Rc<Self>>,
}

impl CounterStyleMap {
    fn Build(
        inputs: &[ActiveStyleSheetRuleSet],
        layers: &CascadeLayerMap,
        ancestor: Option<Rc<Self>>,
    ) -> Self {
        let mut map = Self {
            styles: HashMap::new(),
            ancestor,
        };
        let mut extensions = HashMap::new();
        let mut winning_layers = HashMap::new();
        for entry in inputs
            .iter()
            .flat_map(|input| input.rule_set.CounterStyleRules())
        {
            let rule = entry.value.as_ref();
            let name = &rule.name;
            if winning_layers.get(name).is_some_and(|previous| {
                layers
                    .CompareLayerOrder(*previous, entry.layer.as_ref())
                    .is_gt()
            }) {
                continue;
            }
            if rule.IsValidExtension() {
                map.styles.remove(name);
                extensions.insert(name, rule);
            } else if let Some(style) = rule.CreateCounterStyle() {
                extensions.remove(name);
                map.Insert(name, style);
            } else {
                continue;
            }
            winning_layers.insert(name, entry.layer.as_ref());
        }

        // Forward references see the winning definition, including a later
        // replacement. Bind fallbacks only after every system is known.
        for name in extensions.keys() {
            if !map.styles.contains_key(*name) {
                map.ResolveExtendsFor(name, &extensions);
            }
        }
        map.ResolveFallbacks();
        map
    }

    fn Insert(&mut self, name: &AtomicString, style: CounterStyle) {
        self.styles.insert(
            name.clone(),
            Persistent::from_ptr(MakeGarbageCollected(style)),
        );
    }

    fn Find(&self, name: &AtomicString) -> Option<&Persistent<CounterStyle>> {
        let mut scope = Some(self);
        while let Some(map) = scope {
            if let Some(style) = map.styles.get(name) {
                return Some(style);
            }
            scope = map.ancestor.as_deref();
        }
        None
    }

    fn ResolveExtendsFor<'a>(
        &mut self,
        mut name: &'a AtomicString,
        extensions: &HashMap<&'a AtomicString, &'a StyleRuleCounterStyle>,
    ) {
        let mut chain: Vec<&StyleRuleCounterStyle> = Vec::new();
        let mut visited = HashSet::new();
        while !self.styles.contains_key(name) {
            let Some(&rule) = extensions.get(name) else {
                break;
            };
            if !visited.insert(name) {
                // Only members of the cycle extend decimal. A rule leading
                // into it still inherits the referenced member's overrides.
                let decimal = CounterStyle::Predefined("decimal").unwrap();
                while let Some(member) = chain.pop() {
                    self.Insert(&member.name, member.Extend(&decimal));
                    if member.name == *name {
                        break;
                    }
                }
                break;
            }
            chain.push(rule);
            name = rule.ExtendsName().unwrap();
        }
        for rule in chain.into_iter().rev() {
            let target = rule.ExtendsName().unwrap();
            let style = if let Some(base) = self.Find(target) {
                rule.Extend(unsafe { &*base.Get() })
            } else {
                // An unknown name has the same system as decimal.
                rule.Extend(&CounterStyle::Resolve(&target.Utf8()).unwrap())
            };
            self.Insert(&rule.name, style);
        }
    }

    fn ResolveFallbacks(&self) {
        for root in self.styles.values() {
            let style = unsafe { &*root.Get() };
            let Some(name) = style.FallbackName() else {
                continue;
            };
            if let Some(target) = self.Find(name) {
                style.ResolveFallback(target);
            } else if let Some(predefined) = CounterStyle::Predefined(&name.Utf8()) {
                style.ResolveFallback(&Persistent::from_ptr(MakeGarbageCollected(predefined)));
            }
        }
    }
}

impl ScopedRuleCollection {
    // Local RuleSets may survive changes to ancestor sheets. A different
    // parent map requires fresh bindings even when this scope's CSS is intact.
    fn CounterStyles(&self, ancestor: Option<Rc<CounterStyleMap>>) -> Rc<CounterStyleMap> {
        let mut slot = self.counter_styles.borrow_mut();
        if let Some(map) = slot.as_ref() {
            if map.ancestor.as_ref().map(Rc::as_ptr) == ancestor.as_ref().map(Rc::as_ptr) {
                return map.clone();
            }
        }
        let layers = self
            .resolver
            .GetCascadeLayerMap()
            .expect("author collection");
        let map = Rc::new(CounterStyleMap::Build(&self.inputs, layers, ancestor));
        *slot = Some(map.clone());
        map
    }
}

impl ScopedRuleCollectionCache {
    // Page rules and their named counters share the document's active author
    // collection. Shadow-root rules are not visible to page margin boxes.
    pub fn FindDocumentCounterStyle(
        self: &Rc<Self>,
        author: &Rc<Vec<ActiveStyleSheetRuleSet>>,
        root: usize,
        name: &AtomicString,
    ) -> Option<Persistent<CounterStyle>> {
        let collection = ScopedRules(Some(self), author, root, root)?;
        collection.CounterStyles(None).Find(name).cloned()
    }
}

impl StyleResolver<'_, '_> {
    fn CounterStylesFor(&self, element: usize) -> Option<Rc<CounterStyleMap>> {
        let mut collections = Vec::new();
        let mut scope = Some(self.TreeScopeOf(element));
        while let Some(root) = scope {
            if let Some(collection) = self.ScopedRuleCollectionFor(root) {
                if collection
                    .inputs
                    .iter()
                    .any(|input| !input.rule_set.CounterStyleRules().is_empty())
                {
                    collections.push(collection);
                }
            }
            scope = self.ParentTreeScope(root);
        }
        // Resolve references in ancestors first, in their own tree scopes.
        collections
            .into_iter()
            .rev()
            .fold(None, |parent, scope| Some(scope.CounterStyles(parent)))
    }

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
        let scope = self.CounterStylesFor(state.element);
        let binding = scope
            .as_ref()
            .and_then(|map| map.Find(kind.GetCounterStyleName()));
        if let Some(bound) = kind.RebindCounterStyle(binding) {
            state.builder.SetListStyleType(&bound);
        }
    }
}
