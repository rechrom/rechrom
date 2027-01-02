// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: core/css/counter_style_map.cc:70-195,254-282.
use super::*;
use dom::style_document::IStyleDocument;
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

// core/css/style_engine.cc:4765-4789. Only scopes that define a name
// need an entry. Each computed map already links its nearest ancestor.
struct CounterStyleMaps(HashMap<usize, Rc<CounterStyleMap>>);

impl dom::style_state::ICounterStyleResolver for CounterStyleMaps {
    fn FindCounterStyle(
        &self,
        root: dom::LiveNode<'_>,
        name: &AtomicString,
    ) -> Option<Persistent<CounterStyle>> {
        let document = root.GetDocument();
        let mut scope = root.Index();
        loop {
            if let Some(map) = self.0.get(&scope) {
                return map.Find(name).cloned();
            }
            scope = document.TreeScopeRoot(document.Traverse(scope, dom::style_document::StyleRelation::ShadowHost).First()?);
        }
    }
}

impl ScopedRuleCollectionCache {
    pub fn CounterStylesForDocument(
        self: &Rc<Self>,
        document: &StyleDocument,
        author: &Rc<Vec<ActiveStyleSheetRuleSet>>,
    ) -> Option<Rc<dyn dom::style_state::ICounterStyleResolver>> {
        let root = document.Root().index;
        let mut maps = HashMap::new();
        for sheet in author.iter().filter(|s| !s.rule_set.CounterStyleRules().is_empty()) {
            let scope = sheet.tree_scope_root.unwrap_or(root);
            if maps.contains_key(&scope) {
                continue;
            }
            if let Some(map) = CounterStylesForScope(document, scope, |scope| {
                ScopedRules(Some(self), author, root, scope)
            }) {
                maps.insert(scope, map);
            }
        }
        (!maps.is_empty()).then(|| Rc::new(CounterStyleMaps(maps)) as Rc<_>)
    }
}

fn CounterStylesForScope(
    document: &StyleDocument,
    scope: usize,
    mut collection_for: impl FnMut(usize) -> Option<Rc<ScopedRuleCollection>>,
) -> Option<Rc<CounterStyleMap>> {
    let mut collections = Vec::new();
    let mut current = Some(scope);
    while let Some(root) = current {
        if let Some(collection) = collection_for(root) {
            if collection.inputs.iter().any(|s| !s.rule_set.CounterStyleRules().is_empty()) {
                collections.push(collection);
            }
        }
        current = document.Traverse(root, dom::style_document::StyleRelation::ShadowHost).First().map(|host| document.TreeScopeRoot(host));
    }
    collections.into_iter().rev()
        .fold(None, |parent, scope| Some(scope.CounterStyles(parent)))
}

impl StyleResolver<'_, '_> {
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
        // core/style/list_style_type_data.cc:80-99. ::part can name
        // the outer tree and ::slotted the slot's tree.
        let scope = self.document.StyleSheets().ScopeRoot(unsafe { kind.GetTreeScope().as_ref() })
            .and_then(|root| CounterStylesForScope(self.document, root, |scope| {
                self.ScopedRuleCollectionFor(scope)
            }));
        let binding = scope
            .as_ref()
            .and_then(|map| map.Find(kind.GetCounterStyleName()));
        if let Some(bound) = kind.RebindCounterStyle(binding) {
            state.builder.SetListStyleType(&bound);
        }
    }
}
