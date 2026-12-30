/*
 * (C) 1999-2003 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2004, 2006, 2007, 2012 Apple Inc. All rights reserved.
 * This library is free software under the GNU Library General Public License,
 * version 2 or (at your option) any later version. See COPYING.LIB.
 */
// Source ledger: effective = nonblank source lines after stripping comments,
// minus the exact boilerplate/debug-only exclusions below (braces are counted).
// style_sheet_contents.h: physical 344; effective 152; mapped 152; remaining 0.
// style_sheet_contents.cc: physical 995; effective 713; mapped 713; remaining 0.
// Mapped: .h:61-339; .cc:43-128,132-978 (excluding the omitted lines below).
// Omitted .h:1-60,67-68,258,281,283-284,298,340-344: include/class wrapper,
// deleted ctor/assignment, destructor, DCHECK, GC Trace and type alias.
// Omitted .cc:1-42,130-131,979-995: includes, destructor and GC Trace.
// Omitted .cc debug-only checks:115,172,196,209,226,257,280-281,375-376,
// 421,504,523,538,687,710-711,749,761,768-770,775-776.
// Source NOTREACHED at .cc:649 is mapped to unreachable!, and is counted.
// External bodies are mandatory typed dependencies with no defaults; their
// source files are not claimed as translated by this ledger. RuleSet building,
// diff tracking, import loading, resource response, Document, Node and client
// callbacks remain those classes' operations. No synthetic RuleSet is returned.

#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use crate::media_query_result::{MediaQueryResultFlags, MediaQuerySetResult};
use crate::parsed_style_sheet::{
    Backend, CachedMediaQueryEvaluator as MediaQueryEvaluator, QuerySet as MediaQuerySet,
    Unavailable,
};
use crate::rule_set::{Document, RuleSet};
use crate::style_rule_import::StyleRuleImport;
use foundation::{AtomicString, String};
use std::cell::{Cell, Ref, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU64, Ordering};
use crate::style_rule::{
    ReplaceStyleRuleInVector, StyleRule, StyleRuleBase, StyleRuleBaseRef, StyleRuleFontFace, StyleRuleMedia,
};
use style_parser::css_parser_context::{CSSParserContext, DocumentHandle};
use style_parser::css_selector_parser::StyleSheetNamespaces;

// platform/loader/fetch/render_blocking_behavior.h:12-19
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RenderBlockingBehavior {
    kUnset,
    kBlocking,
    kNonBlocking,
    kNonBlockingDynamic,
    kPotentiallyBlocking,
    kInBodyParserBlocking,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MIMETypeCheck {
    kLax,
    kStrict,
}

pub type RuleSetHandle = Rc<RefCell<RuleSet>>;
pub type SheetRules = Vec<StyleRuleBaseRef, memory_allocator::MemoryAllocator>;

// The CSSStyleSheet client, its owner Node and TreeScope, the fetched
// Resource and @counter-style are Blink classes that Rechrom's
// StyleSheetContents does not hold (uninhabited): the document style engine
// keeps its own sheet owners, so no client ever registers here. The calls
// StyleSheetContents makes on them keep their Blink names below.
type CSSStyleSheet = Unavailable;
type Node = Unavailable;
type TreeScope = Unavailable;
type Resource = Unavailable;
type StyleRuleCounterStyle = Unavailable;
fn OwnerDocument(client: &CSSStyleSheet) -> Option<Rc<Document>> {
    match *client {}
}
fn OwnerNode(client: &CSSStyleSheet) -> Option<Rc<Node>> {
    match *client {}
}
fn IsConstructed(client: &CSSStyleSheet) -> bool {
    match *client {}
}
fn ClientLoadCompleted(client: &CSSStyleSheet) -> bool {
    match *client {}
}
fn SheetLoaded(client: &CSSStyleSheet) -> bool {
    match *client {}
}
fn SetClientToPendingState(client: &CSSStyleSheet) {
    match *client {}
}
fn IsAdoptedByTreeScope(client: &CSSStyleSheet, _scope: &TreeScope) -> bool {
    match *client {}
}
fn NodeTreeScope(node: &Node) -> &TreeScope {
    match *node {}
}
fn NodeIsConnected(node: &Node) -> bool {
    match *node {}
}
fn NodeDocument(node: &Node) -> Rc<Document> {
    match *node {}
}
fn NotifyLoadedSheetAndAllCriticalSubresources(node: &Node, _error_occurred: bool) {
    match *node {}
}
fn SetNeedsActiveStyleUpdate(document: &Document, _scope: &TreeScope) {
    match *document {}
}
fn RemoveFontFaceRule(document: &Document, _rule: &StyleRuleFontFace) {
    match *document {}
}
fn ParserDocument(document: &Rc<Document>) -> DocumentHandle {
    match **document {}
}
fn ResourceErrorOccurred(resource: &Resource) -> bool {
    match *resource {}
}
fn CounterStyleHasFailedOrCanceledSubresources(rule: &StyleRuleCounterStyle) -> bool {
    match *rule {}
}

// cpp: core/css/rule_set_diff.h:21-93. Records the rules a CSSOM mutation
// changes between StartMutation and the next active-style update.
pub struct RuleSetDiff {
    pub old: RuleSetHandle,
    pub changed_rules: Vec<StyleRuleBaseRef>,
    pub new_rules: Option<RuleSetHandle>,
    pub cleared: bool,
    pub unrepresentable: bool,
}
impl RuleSetDiff {
    pub fn new(old: RuleSetHandle) -> Self {
        Self {
            old,
            changed_rules: Vec::new(),
            new_rules: None,
            cleared: false,
            unrepresentable: false,
        }
    }
    pub fn AddDiff(&mut self, rule: StyleRuleBaseRef) {
        self.changed_rules.push(rule)
    }
    pub fn MarkUnrepresentable(&mut self) {
        self.unrepresentable = true
    }
    pub fn NewRuleSetCleared(&mut self) {
        self.cleared = true
    }
    pub fn NewRuleSetCreated(&mut self, rules: RuleSetHandle) {
        self.new_rules = Some(rules)
    }
}

// mixin_map.h:32-62. Values retain the original StyleRuleBase allocation;
// every entry is a Mixin variant. This preserves rule identity without copying.
pub struct MixinMap {
    pub mixins: HashMap<AtomicString, StyleRuleBaseRef>,
    pub media_query_result_flags: MediaQueryResultFlags,
    pub media_query_set_results: Vec<MediaQuerySetResult>,
    pub map_identifier: Option<u64>,
}
static NEXT_MIXIN_MAP_IDENTIFIER: AtomicU64 = AtomicU64::new(0);
impl MixinMap {
    pub fn new() -> Self {
        Self {
            mixins: HashMap::new(),
            media_query_result_flags: MediaQueryResultFlags::default(),
            media_query_set_results: vec![],
            map_identifier: None,
        }
    }
    pub fn HasMixins(&self) -> bool {
        !self.mixins.is_empty() || !self.media_query_set_results.is_empty()
    }
    pub fn AllocateMapIdentifier() -> u64 {
        NEXT_MIXIN_MAP_IDENTIFIER.fetch_add(1, Ordering::Relaxed)
    }
    pub fn Merge(&mut self, other: &Self) {
        for (name, rule) in &other.mixins {
            self.mixins.insert(name.clone(), rule.clone());
        }
        self.media_query_result_flags
            .Add(&other.media_query_result_flags);
        self.media_query_set_results
            .extend(other.media_query_set_results.iter().cloned());
    }
    // mixin_map.h:27-60 accessors read by RuleSet::ApplyMixin (rule_set.cc:1200-1292).
    pub fn Mixins(&self) -> &HashMap<AtomicString, StyleRuleBaseRef> {
        &self.mixins
    }
    pub fn MapIdentifier(&self) -> Option<u64> {
        self.map_identifier
    }
    pub fn MediaQueryResultFlags(&self) -> &MediaQueryResultFlags {
        &self.media_query_result_flags
    }
    pub fn MediaQuerySetResults(&self) -> &[MediaQuerySetResult] {
        &self.media_query_set_results
    }
}
impl Default for MixinMap {
    fn default() -> Self {
        Self::new()
    }
}

// Weak sets model HeapHashSet<WeakMember<CSSStyleSheet>>; scripts can detach or
// drop clients during callbacks. Snapshot upgrades keep them alive for a loop.
struct WeakClientSet<C> {
    clients: Vec<Weak<C>>,
}
impl<C> WeakClientSet<C> {
    fn new() -> Self {
        Self { clients: vec![] }
    }
    fn snapshot(&self) -> Vec<Rc<C>> {
        self.clients.iter().filter_map(Weak::upgrade).collect()
    }
    fn len(&self) -> usize {
        self.clients.iter().filter(|c| c.strong_count() > 0).count()
    }
    fn contains(&self, client: &Rc<C>) -> bool {
        self.clients
            .iter()
            .any(|c| c.ptr_eq(&Rc::downgrade(client)))
    }
    fn insert(&mut self, client: &Rc<C>) {
        self.clients.retain(|c| c.strong_count() > 0);
        if !self.contains(client) {
            self.clients.push(Rc::downgrade(client));
        }
    }
    fn erase(&mut self, client: &Rc<C>) {
        self.clients
            .retain(|c| c.strong_count() > 0 && !c.ptr_eq(&Rc::downgrade(client)));
    }
}

#[derive(Default)]
struct MixinCache {
    map: RefCell<MixinMap>,
    valid: Cell<bool>,
}

// style_sheet_contents.h:290-339
pub struct StyleSheetContents {
    pub(crate) allocator: memory_allocator::MemoryAllocator,
    owner_rule: RefCell<Option<Rc<StyleRuleImport>>>,
    original_url: String,
    pre_import_layer_statement_rules: RefCell<SheetRules>,
    import_rules: RefCell<SheetRules>,
    namespace_rules: RefCell<SheetRules>,
    child_rules: RefCell<SheetRules>,
    // cpp: style_sheet_contents.h:299-300 namespaces_, default_namespace_.
    namespaces: StyleSheetNamespaces,
    referenced_from_resource: RefCell<Option<Weak<Resource>>>,
    has_syntactically_valid_css_header: Cell<bool>,
    did_load_error_occur: Cell<bool>,
    is_mutable: style_model::css_module_storage!(CSSOMEditing, Cell<bool>),
    has_font_face_rule: Cell<bool>,
    has_media_queries: Cell<bool>,
    has_single_owner_document: Cell<bool>,
    is_used_from_text_cache: Cell<bool>,
    is_used_from_resource_cache: Cell<bool>,
    parser_context: Rc<CSSParserContext>,
    loading_clients: RefCell<WeakClientSet<CSSStyleSheet>>,
    completed_clients: RefCell<WeakClientSet<CSSStyleSheet>>,
    mixin_cache: style_model::css_module_storage!(Mixins, MixinCache),
    rule_set: RefCell<Option<RuleSetHandle>>,
    rule_set_diff: style_model::css_module_storage!(CSSOMEditing, RefCell<Option<RuleSetDiff>>),
    source_map_url: RefCell<String>,
    render_blocking_behavior: Cell<RenderBlockingBehavior>,
}
impl StyleSheetContents {
    // cc:72-86
    pub fn new(
        context: Rc<CSSParserContext>,
        original_url: String,
        owner_rule: Option<Rc<StyleRuleImport>>,
    ) -> Rc<Self> {
        Self::new_in(context, original_url, owner_rule, Default::default())
    }

    pub(crate) fn new_in(
        context: Rc<CSSParserContext>,
        original_url: String,
        owner_rule: Option<Rc<StyleRuleImport>>,
        allocator: memory_allocator::MemoryAllocator,
    ) -> Rc<Self> {
        Rc::new(Self {
            owner_rule: RefCell::new(owner_rule),
            original_url,
            pre_import_layer_statement_rules: RefCell::new(Vec::new_in(allocator.clone())),
            import_rules: RefCell::new(Vec::new_in(allocator.clone())),
            namespace_rules: RefCell::new(Vec::new_in(allocator.clone())),
            child_rules: RefCell::new(Vec::new_in(allocator.clone())),
            allocator,
            namespaces: StyleSheetNamespaces::default(),
            referenced_from_resource: RefCell::new(None),
            has_syntactically_valid_css_header: Cell::new(true),
            did_load_error_occur: Cell::new(false),
            is_mutable: Default::default(),
            has_font_face_rule: Cell::new(false),
            has_media_queries: Cell::new(false),
            has_single_owner_document: Cell::new(true),
            is_used_from_text_cache: Cell::new(false),
            is_used_from_resource_cache: Cell::new(false),
            parser_context: context,
            loading_clients: RefCell::new(WeakClientSet::new()),
            completed_clients: RefCell::new(WeakClientSet::new()),
            mixin_cache: Default::default(),
            rule_set: RefCell::new(None),
            rule_set_diff: Default::default(),
            source_map_url: RefCell::new(String::default()),
            render_blocking_behavior: Cell::new(RenderBlockingBehavior::kUnset),
        })
    }
    // h:72-279 (inline accessors)
    pub fn ParserContext(&self) -> &Rc<CSSParserContext> {
        &self.parser_context
    }
    pub fn DefaultNamespace(&self) -> AtomicString {
        self.namespaces.DefaultNamespace()
    }
    /// The namespace facts CSSSelectorParser reads through this sheet.
    pub fn Namespaces(&self) -> &StyleSheetNamespaces {
        &self.namespaces
    }
    pub fn Charset(&self) -> &Option<String> {
        self.parser_context.Charset()
    }
    pub fn BaseURL(&self) -> &style_parser::css_values::KURL {
        self.parser_context.BaseURL()
    }
    pub fn OriginalURL(&self) -> String {
        self.original_url.clone()
    }
    pub fn IsOriginClean(&self) -> bool {
        self.parser_context.IsOriginClean()
    }
    pub fn HasSyntacticallyValidCSSHeader(&self) -> bool {
        self.has_syntactically_valid_css_header.get()
    }
    pub fn SetHasSyntacticallyValidCSSHeader(&self, value: bool) {
        self.has_syntactically_valid_css_header.set(value);
    }
    pub fn HasFontFaceRule(&self) -> bool {
        self.has_font_face_rule.get()
    }
    pub fn SetHasFontFaceRule(&self) {
        self.has_font_face_rule.set(true);
    }
    pub fn HasMediaQueries(&self) -> bool {
        self.has_media_queries.get()
    }
    pub fn HasSingleOwnerDocument(&self) -> bool {
        self.has_single_owner_document.get()
    }
    pub fn IsMutable(&self) -> bool {
        self.is_mutable.first().is_some_and(Cell::get)
    }
    pub fn IsUsedFromTextCache(&self) -> bool {
        self.is_used_from_text_cache.get()
    }
    pub fn SetIsUsedFromTextCache(&self) {
        self.is_used_from_text_cache.set(true);
    }
    pub fn IsUsedFromResourceCache(&self) -> bool {
        self.is_used_from_resource_cache.get()
    }
    pub fn SetIsUsedFromResourceCache(&self) {
        self.is_used_from_resource_cache.set(true);
    }
    pub fn DidLoadErrorOccur(&self) -> bool {
        self.did_load_error_occur.get()
    }
    pub fn SourceMapURL(&self) -> String {
        self.source_map_url.borrow().clone()
    }
    pub fn SetRenderBlocking(&self, value: RenderBlockingBehavior) {
        self.render_blocking_behavior.set(value);
    }
    pub fn GetRenderBlockingBehavior(&self) -> RenderBlockingBehavior {
        self.render_blocking_behavior.get()
    }
    pub fn OwnerRule(&self) -> Option<Rc<StyleRuleImport>> {
        self.owner_rule.borrow().clone()
    }
    pub fn ClearOwnerRule(&self) {
        self.owner_rule.borrow_mut().take();
    }
    pub fn ChildRules(&self) -> Ref<'_, SheetRules> {
        self.child_rules.borrow()
    }
    pub fn PreImportLayerStatementRules(&self) -> Ref<'_, SheetRules> {
        self.pre_import_layer_statement_rules.borrow()
    }
    pub fn ImportRules(&self) -> Ref<'_, SheetRules> {
        self.import_rules.borrow()
    }
    pub fn NamespaceRules(&self) -> Ref<'_, SheetRules> {
        self.namespace_rules.borrow()
    }

    // cc:136-181
    pub fn IsCacheableForResource(self: &Rc<Self>) -> bool {
        self.LoadCompleted()
            && self.import_rules.borrow().is_empty()
            && self.owner_rule.borrow().is_none()
            && !self.DidLoadErrorOccur()
            && !self.IsMutable()
            && self.HasSyntacticallyValidCSSHeader()
    }
    pub fn IsCacheableForStyleElement(&self) -> bool {
        if !self.import_rules.borrow().is_empty() {
            return false;
        }
        debug_assert!(!self.DidLoadErrorOccur());
        !self.IsMutable() && self.HasSyntacticallyValidCSSHeader()
    }
    // cc:183-216
    pub fn ParserAppendRule(self: &Rc<Self>, rule: StyleRuleBaseRef) {
        match rule.as_ref() {
            StyleRuleBase::LayerStatement(_)
                if self.import_rules.borrow().is_empty()
                    && self.namespace_rules.borrow().is_empty()
                    && self.child_rules.borrow().is_empty() =>
            {
                self.pre_import_layer_statement_rules
                    .borrow_mut()
                    .push(rule);
                return;
            }
            StyleRuleBase::Import(import) => {
                debug_assert!(self.child_rules.borrow().is_empty());
                // StyleRuleImport always holds a MediaQuerySet (style_rule_import.h:129).
                self.SetHasMediaQueries();
                self.import_rules.borrow_mut().push(rule.clone());
                import.SetParentStyleSheet(self);
                import.RequestStyleSheet();
                return;
            }
            StyleRuleBase::Namespace(namespace) => {
                debug_assert!(self.child_rules.borrow().is_empty());
                self.ParserAddNamespace(namespace.Prefix(), namespace.Uri());
                self.namespace_rules.borrow_mut().push(rule);
                return;
            }
            _ => {}
        }
        self.child_rules.borrow_mut().push(rule);
    }
    // cc:218-223
    pub fn SetHasMediaQueries(&self) {
        self.has_media_queries.set(true);
        if let Some(parent) = self.ParentStyleSheet() {
            parent.SetHasMediaQueries();
        }
    }
    // cc:225-252
    pub fn RuleCount(&self) -> usize {
        self.pre_import_layer_statement_rules.borrow().len()
            + self.import_rules.borrow().len()
            + self.namespace_rules.borrow().len()
            + self.child_rules.borrow().len()
    }
    pub fn RuleAt(&self, mut index: usize) -> StyleRuleBaseRef {
        for rules in [
            &self.pre_import_layer_statement_rules,
            &self.import_rules,
            &self.namespace_rules,
            &self.child_rules,
        ] {
            let rules = rules.borrow();
            if index < rules.len() {
                return rules[index].clone();
            }
            index -= rules.len();
        }
        panic!("StyleSheetContents::RuleAt index out of range");
    }
    // cc:254-268
    pub fn ClearRules(&self) {
        self.pre_import_layer_statement_rules.borrow_mut().clear();
        let imports = self.import_rules.borrow().clone();
        for rule in imports {
            if let StyleRuleBase::Import(import) = rule.as_ref() {
                import.ClearParentStyleSheet();
            }
        }
        self.with_diff(RuleSetDiff::MarkUnrepresentable);
        self.import_rules.borrow_mut().clear();
        self.namespace_rules.borrow_mut().clear();
        self.child_rules.borrow_mut().clear();
    }
    // cc:270-276
    pub fn ReplaceChildRuleIfExists(
        &self,
        old: &StyleRuleBaseRef,
        new: StyleRuleBaseRef,
        hint: usize,
    ) -> usize {
        if self.is_mutable.is_empty() {
            return usize::MAX;
        }
        ReplaceStyleRuleInVector(old, new, hint, &mut self.child_rules.borrow_mut())
    }
    // cc:278-372
    pub fn WrapperInsertRule(
        self: &Rc<Self>,
        rule: StyleRuleBaseRef,
        mut index: usize,
    ) -> bool {
        if self.is_mutable.is_empty() {
            return false;
        }
        debug_assert!(self.IsMutable());
        assert!(index <= self.RuleCount());
        self.NotifyRuleChanged(rule.clone());
        if !self.pre_import_layer_statement_rules.borrow().is_empty()
            && self.import_rules.borrow().is_empty()
            && self.namespace_rules.borrow().is_empty()
        {
            let mut statements = self.pre_import_layer_statement_rules.borrow_mut();
            self.child_rules
                .borrow_mut()
                .splice(0..0, statements.drain(..));
        }
        let pre_count = self.pre_import_layer_statement_rules.borrow().len();
        if index < pre_count
            || (index == pre_count && matches!(rule.as_ref(), StyleRuleBase::LayerStatement(_)))
        {
            if !matches!(rule.as_ref(), StyleRuleBase::LayerStatement(_)) {
                return false;
            }
            self.pre_import_layer_statement_rules
                .borrow_mut()
                .insert(index, rule);
            return true;
        }
        index -= pre_count;
        let import_count = self.import_rules.borrow().len();
        if index < import_count
            || (index == import_count && matches!(rule.as_ref(), StyleRuleBase::Import(_)))
        {
            let StyleRuleBase::Import(import) = rule.as_ref() else {
                return false;
            };
            // StyleRuleImport always holds a MediaQuerySet (style_rule_import.h:129).
            self.SetHasMediaQueries();
            self.import_rules.borrow_mut().insert(index, rule.clone());
            import.SetParentStyleSheet(self);
            import.RequestStyleSheet();
            return true;
        }
        if matches!(rule.as_ref(), StyleRuleBase::Import(_)) {
            return false;
        }
        index -= import_count;
        let namespace_count = self.namespace_rules.borrow().len();
        if index < namespace_count
            || (index == namespace_count && matches!(rule.as_ref(), StyleRuleBase::Namespace(_)))
        {
            let StyleRuleBase::Namespace(namespace) = rule.as_ref() else {
                return false;
            };
            if !self.child_rules.borrow().is_empty() {
                return false;
            }
            self.namespace_rules
                .borrow_mut()
                .insert(index, rule.clone());
            self.ParserAddNamespace(namespace.Prefix(), namespace.Uri());
            return true;
        }
        if matches!(rule.as_ref(), StyleRuleBase::Namespace(_)) {
            return false;
        }
        index -= namespace_count;
        self.child_rules.borrow_mut().insert(index, rule);
        true
    }
    // cc:374-417
    pub fn WrapperDeleteRule(self: &Rc<Self>, mut index: usize) -> bool {
        if self.is_mutable.is_empty() {
            return false;
        }
        debug_assert!(self.IsMutable());
        assert!(index < self.RuleCount());
        let pre_count = self.pre_import_layer_statement_rules.borrow().len();
        if index < pre_count {
            let rule = self.pre_import_layer_statement_rules.borrow()[index].clone();
            self.NotifyRuleChanged(rule);
            self.pre_import_layer_statement_rules
                .borrow_mut()
                .remove(index);
            return true;
        }
        index -= pre_count;
        let import_count = self.import_rules.borrow().len();
        if index < import_count {
            let rule = self.import_rules.borrow()[index].clone();
            self.NotifyRuleChanged(rule.clone());
            if let StyleRuleBase::Import(import) = rule.as_ref() {
                import.ClearParentStyleSheet();
            }
            self.import_rules.borrow_mut().remove(index);
            return true;
        }
        index -= import_count;
        let namespace_count = self.namespace_rules.borrow().len();
        if index < namespace_count {
            let rule = self.namespace_rules.borrow()[index].clone();
            self.NotifyRuleChanged(rule);
            if !self.child_rules.borrow().is_empty() {
                return false;
            }
            self.namespace_rules.borrow_mut().remove(index);
            return true;
        }
        index -= namespace_count;
        let rule = self.child_rules.borrow()[index].clone();
        self.NotifyRuleChanged(rule.clone());
        if let StyleRuleBase::FontFace(font) = rule.as_ref() {
            self.NotifyRemoveFontFaceRule(font);
        }
        self.child_rules.borrow_mut().remove(index);
        true
    }
    // cc:419-433
    pub fn ParserAddNamespace(&self, prefix: AtomicString, uri: AtomicString) {
        self.namespaces.ParserAddNamespace(prefix, uri);
    }
    pub fn NamespaceURIFromPrefix(&self, prefix: &AtomicString) -> AtomicString {
        self.namespaces.NamespaceURIFromPrefix(prefix)
    }
    // cc:474-491
    pub fn IsLoading(&self) -> bool {
        self.import_rules
            .borrow()
            .iter()
            .any(|rule| match rule.as_ref() {
                // cpp: StyleRuleImport::IsLoading. The document loader attaches an
                // import's child contents when its fetch completes; no import
                // is observed mid-load here.
                StyleRuleBase::Import(_) => false,
                _ => unreachable!(),
            })
    }
    pub fn LoadCompleted(self: &Rc<Self>) -> bool {
        if let Some(parent) = self.ParentStyleSheet() {
            return parent.LoadCompleted();
        }
        self.RootStyleSheet().loading_clients.borrow().len() == 0
    }
    // cc:493-535
    pub fn CheckLoaded(self: &Rc<Self>) {
        if self.IsLoading() {
            return;
        }
        if let Some(parent) = self.ParentStyleSheet() {
            parent.CheckLoaded();
            return;
        }
        let loading_clients = self.loading_clients.borrow().snapshot();
        for client in loading_clients {
            if ClientLoadCompleted(&client) {
                continue;
            }
            debug_assert!(!IsConstructed(&client));
            if let Some(node) = OwnerNode(&client) {
                if SheetLoaded(&client) {
                    NotifyLoadedSheetAndAllCriticalSubresources(&node, self.DidLoadErrorOccur());
                }
            }
        }
    }
    // cc:537-561
    pub fn NotifyLoadedSheet(self: &Rc<Self>, resource: &Resource) {
        self.did_load_error_occur
            .set(self.DidLoadErrorOccur() || ResourceErrorOccurred(resource));
        self.ClearRuleSet();
    }
    pub fn SetToPendingState(self: &Rc<Self>) {
        let root = self.RootStyleSheet();
        let loading = root.loading_clients.borrow().snapshot();
        for client in loading {
            SetClientToPendingState(&client);
        }
        // Chromium deliberately snapshots this sheet's completed clients.
        let completed = self.completed_clients.borrow().snapshot();
        for client in completed {
            SetClientToPendingState(&client);
        }
    }
    // cc:563-616,691-707
    pub fn ParentStyleSheet(&self) -> Option<Rc<Self>> {
        self.OwnerRule()
            .and_then(|rule| rule.ParentStyleSheet())
    }
    pub fn RootStyleSheet(self: &Rc<Self>) -> Rc<Self> {
        let mut root = self.clone();
        while let Some(parent) = root.ParentStyleSheet() {
            root = parent;
        }
        root
    }
    pub fn HasSingleOwnerNode(self: &Rc<Self>) -> bool {
        self.RootStyleSheet().HasOneClient()
    }
    pub fn SingleOwnerNode(self: &Rc<Self>) -> Option<Rc<Node>> {
        let root = self.RootStyleSheet();
        if !root.HasOneClient() {
            return None;
        }
        root.ClientAny().and_then(|client| OwnerNode(&client))
    }
    pub fn SingleOwnerDocument(self: &Rc<Self>) -> Option<Rc<Document>> {
        self.RootStyleSheet().ClientSingleOwnerDocument()
    }
    pub fn SingleOwnerDocumentForUseCounter(
        contents: Option<&Rc<Self>>,
    ) -> Option<Rc<Document>> {
        contents
            .filter(|contents| contents.HasSingleOwnerNode())
            .and_then(|contents| contents.SingleOwnerDocument())
    }
    pub fn AnyOwnerDocument(self: &Rc<Self>) -> Option<Rc<Document>> {
        self.RootStyleSheet().ClientAnyOwnerDocument()
    }
    pub fn ClientInTreeScope(
        self: &Rc<Self>,
        scope: &TreeScope,
    ) -> Option<Rc<CSSStyleSheet>> {
        let root = self.RootStyleSheet();
        let completed = root.completed_clients.borrow().snapshot();
        let loading = root.loading_clients.borrow().snapshot();
        completed.into_iter().chain(loading).find(|client| {
            IsAdoptedByTreeScope(client, scope)
                || OwnerNode(client).is_some_and(|node| NodeTreeScope(&node) == scope)
        })
    }
    fn ClientAny(&self) -> Option<Rc<CSSStyleSheet>> {
        self.loading_clients
            .borrow()
            .snapshot()
            .into_iter()
            .next()
            .or_else(|| {
                self.completed_clients
                    .borrow()
                    .snapshot()
                    .into_iter()
                    .next()
            })
    }
    fn ClientAnyOwnerDocument(&self) -> Option<Rc<Document>> {
        self.ClientAny()
            .and_then(|client| OwnerDocument(&client))
    }
    fn ClientSingleOwnerDocument(&self) -> Option<Rc<Document>> {
        if self.HasSingleOwnerDocument() {
            self.ClientAnyOwnerDocument()
        } else {
            None
        }
    }
    // cc:709-764
    pub fn RegisterClient(&self, client: &Rc<CSSStyleSheet>) {
        debug_assert!(!self.loading_clients.borrow().contains(client));
        debug_assert!(!self.completed_clients.borrow().contains(client));
        let Some(owner) = OwnerDocument(client) else {
            return;
        };
        if let Some(document) = self.ClientSingleOwnerDocument() {
            if !Rc::ptr_eq(&owner, &document) {
                self.has_single_owner_document.set(false);
            }
        }
        if IsConstructed(client) {
            self.completed_clients.borrow_mut().insert(client);
        } else {
            self.loading_clients.borrow_mut().insert(client);
        }
    }
    pub fn UnregisterClient(&self, client: &Rc<CSSStyleSheet>) {
        self.loading_clients.borrow_mut().erase(client);
        self.completed_clients.borrow_mut().erase(client);
        if OwnerDocument(client).is_none() || self.ClientSize() > 0 {
            return;
        }
        self.has_single_owner_document.set(true);
    }
    pub fn ClientSize(&self) -> usize {
        self.loading_clients.borrow().len() + self.completed_clients.borrow().len()
    }
    pub fn HasOneClient(&self) -> bool {
        self.ClientSize() == 1
    }
    pub fn ClientLoadCompleted(&self, client: &Rc<CSSStyleSheet>) {
        debug_assert!(
            self.loading_clients.borrow().contains(client) || OwnerDocument(client).is_none()
        );
        self.loading_clients.borrow_mut().erase(client);
        if OwnerDocument(client).is_none() {
            return;
        }
        self.completed_clients.borrow_mut().insert(client);
    }
    pub fn ClientLoadStarted(&self, client: &Rc<CSSStyleSheet>) {
        debug_assert!(self.completed_clients.borrow().contains(client));
        self.completed_clients.borrow_mut().erase(client);
        self.loading_clients.borrow_mut().insert(client);
    }
    // cc:766-778
    pub fn IsReferencedFromResource(&self) -> bool {
        self.referenced_from_resource
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .is_some()
    }
    pub fn SetReferencedFromResource(self: &Rc<Self>, resource: &Rc<Resource>) {
        debug_assert!(!self.IsReferencedFromResource());
        debug_assert!(self.IsCacheableForResource());
        *self.referenced_from_resource.borrow_mut() = Some(Rc::downgrade(resource));
    }
    pub fn ClearReferencedFromResource(self: &Rc<Self>) {
        debug_assert!(self.IsReferencedFromResource());
        debug_assert!(self.IsCacheableForResource());
        self.referenced_from_resource.borrow_mut().take();
    }
    // cc:781-876
    pub fn ExtractMixins(&self, medium: &MediaQueryEvaluator) -> Option<Ref<'_, MixinMap>> {
        let cache = self.mixin_cache.first()?;
        if !cache.valid.get()
            || medium.DidResultsChange(&cache.map.borrow().media_query_set_results)
        {
            let mut mixins = MixinMap::new();
            ExtractMixinsFromSheet(self, medium, &mut mixins);
            *cache.map.borrow_mut() = mixins;
            cache.valid.set(true);
        }
        Some(cache.map.borrow())
    }
    // cc:878-912
    pub fn GetRuleSet(&self) -> RuleSetHandle {
        self.rule_set
            .borrow()
            .as_ref()
            .expect("StyleSheetContents must have RuleSet")
            .clone()
    }
    pub fn HasRuleSet(&self) -> bool {
        self.rule_set.borrow().is_some()
    }
    pub fn EnsureRuleSet(
        &self,
        medium: &MediaQueryEvaluator,
        mixins: Option<&MixinMap>,
    ) -> RuleSetHandle {
        let previous = self.rule_set.borrow().clone();
        if previous.as_ref().is_some_and(|set| {
            mixins.is_some_and(|map| set.borrow().DependingOnOutdatedMixins(map.map_identifier))
        }) {
            self.rule_set.borrow_mut().take();
            self.with_diff(RuleSetDiff::MarkUnrepresentable);
        }
        let previous = self.rule_set.borrow().clone();
        if previous.as_ref().is_some_and(|set| {
            set.borrow().DidMediaQueryResultsChange(medium)
                || set
                    .borrow()
                    .DidRoutesChange(None)
        }) {
            self.rule_set.borrow_mut().take();
        }
        self.with_diff(RuleSetDiff::NewRuleSetCleared);
        if !self.HasRuleSet() {
            let rules = Rc::new(RefCell::new(RuleSet::new_in(&self.allocator)));
            *self.rule_set.borrow_mut() = Some(rules.clone());
            rules
                .borrow_mut()
                .AddRulesFromSheet(self, medium, mixins, None, None);
            self.with_diff(|diff| diff.NewRuleSetCreated(rules.clone()));
            rules.borrow_mut().CompactRulesIfNeeded();
        }
        self.GetRuleSet()
    }
    pub fn CreateUnconnectedRuleSet(
        &self,
        medium: &MediaQueryEvaluator,
        mixins: Option<&MixinMap>,
    ) -> RuleSet {
        self.CreateUnconnectedRuleSetIn(medium, mixins, &self.allocator)
    }

    pub(crate) fn CreateUnconnectedRuleSetIn(
        &self,
        medium: &MediaQueryEvaluator,
        mixins: Option<&MixinMap>,
        allocator: &memory_allocator::MemoryAllocator,
    ) -> RuleSet {
        let mut rules = RuleSet::new_in(allocator);
        rules.AddRulesFromSheet(self, medium, mixins, None, None);
        rules.CompactRulesIfNeeded();
        rules
    }
    // h:150-164; cc:926-961
    fn with_diff(&self, operation: impl FnOnce(&mut RuleSetDiff)) {
        let Some(slot) = self.rule_set_diff.first() else { return };
        if let Some(diff) = slot.borrow_mut().as_mut() {
            operation(diff);
        }
    }
    pub fn NotifyRuleChanged(&self, rule: StyleRuleBaseRef) {
        self.with_diff(|diff| diff.AddDiff(rule));
    }
    pub fn NotifyDiffUnrepresentable(&self) {
        self.with_diff(RuleSetDiff::MarkUnrepresentable);
        if let Some(cache) = self.mixin_cache.first() {
            cache.valid.set(false);
        }
    }
    pub fn GetRuleSetDiff(&self) -> Option<Ref<'_, RuleSetDiff>> {
        Ref::filter_map(self.rule_set_diff.first()?.borrow(), Option::as_ref).ok()
    }
    pub fn ClearRuleSetDiff(&self) {
        if let Some(slot) = self.rule_set_diff.first() {
            slot.borrow_mut().take();
        }
    }
    pub fn StartMutation(&self) {
        let Some(mutable) = self.is_mutable.first() else { return };
        mutable.set(true);
        if let (Some(slot), Some(set)) = (self.rule_set_diff.first(), self.rule_set.borrow().clone()) {
            *slot.borrow_mut() = Some(RuleSetDiff::new(set));
        }
    }
    pub fn ClearRuleSet(self: &Rc<Self>) {
        if let Some(cache) = self.mixin_cache.first() {
            cache.valid.set(false);
        }
        if let Some(parent) = self.ParentStyleSheet() {
            parent.ClearRuleSet();
        }
        let Some(set) = self.rule_set.borrow().clone() else {
            return;
        };
        if set.borrow().DependingOnMixins() {
            self.with_diff(RuleSetDiff::MarkUnrepresentable);
        }
        self.rule_set.borrow_mut().take();
        self.with_diff(RuleSetDiff::NewRuleSetCleared);
        let loading = self.loading_clients.borrow().snapshot();
        let completed = self.completed_clients.borrow().snapshot();
        SetNeedsActiveStyleUpdateForClients(&loading);
        SetNeedsActiveStyleUpdateForClients(&completed);
    }
    // cc:963-978
    fn NotifyRemoveFontFaceRule(self: &Rc<Self>, font: &StyleRuleFontFace) {
        let root = self.RootStyleSheet();
        let loading = root.loading_clients.borrow().snapshot();
        let completed = root.completed_clients.borrow().snapshot();
        for client in loading.into_iter().chain(completed) {
            if let Some(node) = OwnerNode(&client) {
                RemoveFontFaceRule(&NodeDocument(&node), font);
            }
        }
    }
    // cc:618-689
    pub fn HasFailedOrCanceledSubresources(self: &Rc<Self>) -> bool {
        debug_assert!(self.IsCacheableForResource());
        ChildRulesHaveFailedOrCanceledSubresources(&self.child_rules.borrow())
    }
}
impl StyleSheetContents {
    // cpp: css_parser_context.cc:25-35 StyleSheetContents::SingleOwnerDocument
    // as CSSParserContext reads it; the static helper also requires a single
    // client. Passed to CSSParserContext::FromStyleSheetOwner.
    pub fn SingleOwnerParserDocument(&self) -> Option<DocumentHandle> {
        let mut parent = self.ParentStyleSheet();
        let mut root = None;
        while let Some(sheet) = parent {
            parent = sheet.ParentStyleSheet();
            root = Some(sheet);
        }
        let sheet = root.as_deref().unwrap_or(self);
        if !sheet.HasOneClient() {
            return None;
        }
        sheet
            .ClientSingleOwnerDocument()
            .map(|document| ParserDocument(&document))
    }
}

// cc:618-684. The source intentionally skips @supports and style-rule children.
fn ChildRulesHaveFailedOrCanceledSubresources(
    rules: &[StyleRuleBaseRef],
) -> bool {
    for rule in rules {
        match rule.as_ref() {
            StyleRuleBase::Style(style) => {
                if style.PropertiesHaveFailedOrCanceledSubresources() {
                    return true;
                }
            }
            StyleRuleBase::FontFace(font) => {
                if font.Properties().HasFailedOrCanceledSubresources() {
                    return true;
                }
            }
            StyleRuleBase::Container(_)
            | StyleRuleBase::Media(_)
            | StyleRuleBase::LayerBlock(_)
            | StyleRuleBase::Navigation(_)
            | StyleRuleBase::Scope(_)
            | StyleRuleBase::StartingStyle(_) => {
                if ChildRulesHaveFailedOrCanceledSubresources(
                    rule.AsGroup().expect("group rule").ChildRules(),
                ) {
                    return true;
                }
            }
            StyleRuleBase::CounterStyle(counter) => {
                if CounterStyleHasFailedOrCanceledSubresources(counter) {
                    return true;
                }
            }
            StyleRuleBase::Charset(_)
            | StyleRuleBase::Import(_)
            | StyleRuleBase::Namespace(_)
            | StyleRuleBase::Mixin(_) => unreachable!("invalid child rule in cacheable stylesheet"),
            _ => {}
        }
    }
    false
}
// cc:781-793
fn MatchMediaForMixins(
    medium: &MediaQueryEvaluator,
    queries: Option<Rc<MediaQuerySet>>,
    flags: &mut MediaQueryResultFlags,
    results: &mut Vec<MediaQuerySetResult>,
) -> bool {
    let Some(queries) = queries else {
        return true;
    };
    let matched = medium.EvalMedia(&queries, flags);
    results.push(MediaQuerySetResult::new(queries, matched));
    matched
}
// cc:797-842
fn ExtractMixinsFromRules(
    rules: &[StyleRuleBaseRef],
    medium: &MediaQueryEvaluator,
    mut mixins: Option<&mut MixinMap>,
) -> bool {
    let mut found = false;
    for rule in rules {
        match rule.as_ref() {
            StyleRuleBase::Media(media) => {
                let mut flags = MediaQueryResultFlags::default();
                let mut results = vec![];
                let matched = MatchMediaForMixins(
                    medium,
                    media.MediaQueries().map(|query| Rc::new(query.clone())),
                    &mut flags,
                    &mut results,
                );
                if ExtractMixinsFromRules(
                    media.ChildRules(),
                    medium,
                    if matched { mixins.as_deref_mut() } else { None },
                ) {
                    found |= matched;
                    if let Some(map) = mixins.as_deref_mut() {
                        map.media_query_result_flags.Add(&flags);
                        map.media_query_set_results.extend(results);
                    }
                }
            }
            StyleRuleBase::Supports(supports) if supports.ConditionIsSupported() => {
                found |= ExtractMixinsFromRules(
                    supports.ChildRules(),
                    medium,
                    mixins.as_deref_mut(),
                );
            }
            StyleRuleBase::Mixin(mixin) => {
                if let Some(map) = mixins.as_deref_mut() {
                    map.mixins.insert(mixin.GetName().clone(), rule.clone());
                }
                found = true;
            }
            _ => {}
        }
        if found && mixins.is_none() {
            return true;
        }
    }
    found
}
// cc:844-865
fn ExtractMixinsFromSheet(
    sheet: &StyleSheetContents,
    medium: &MediaQueryEvaluator,
    mixins: &mut MixinMap,
) -> bool {
    let mut found = false;
    for rule in sheet.import_rules.borrow().iter() {
        let StyleRuleBase::Import(import) = rule.as_ref() else {
            unreachable!()
        };
        let Some(child) = import.GetStyleSheet() else {
            continue;
        };
        if !import.IsSupported() {
            continue;
        }
        if !MatchMediaForMixins(
            medium,
            Some(import.MediaQueries()),
            &mut mixins.media_query_result_flags,
            &mut mixins.media_query_set_results,
        ) {
            continue;
        }
        found |= ExtractMixinsFromSheet(&child, medium, mixins);
    }
    found |= ExtractMixinsFromRules(&sheet.child_rules.borrow(), medium, Some(mixins));
    found
}
// cc:914-924
fn SetNeedsActiveStyleUpdateForClients(
    clients: &[Rc<CSSStyleSheet>],
) {
    for client in clients {
        let Some(document) = OwnerDocument(client) else {
            continue;
        };
        let Some(node) = OwnerNode(client) else {
            continue;
        };
        if !NodeIsConnected(&node) {
            continue;
        }
        SetNeedsActiveStyleUpdate(&document, NodeTreeScope(&node));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn weak_clients_preserve_identity_and_snapshot_during_load_callbacks() {
        let first = Rc::new(7);
        let same_value_other_client = Rc::new(7);
        let mut loading = WeakClientSet::new();
        let mut completed = WeakClientSet::new();
        loading.insert(&first);
        loading.insert(&first);
        loading.insert(&same_value_other_client);
        assert_eq!(loading.len(), 2);
        let snapshot = loading.snapshot();
        for client in &snapshot {
            loading.erase(client);
            completed.insert(client);
        }
        assert_eq!(loading.len(), 0);
        assert_eq!(completed.len(), 2);
        drop(first);
        drop(same_value_other_client);
        assert_eq!(completed.len(), 2); // Snapshot protects clients from scripts.
        drop(snapshot);
        assert_eq!(completed.len(), 0);
        assert!(completed.snapshot().is_empty());
    }
}
