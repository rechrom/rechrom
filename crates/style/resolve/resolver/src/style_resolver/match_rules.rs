// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/css/resolver/style_resolver.cc:571-591,
// 661-1332 (rule matching: MatchUARules, MatchUserRules,
// MatchPresentationalHints, MatchAuthorRules and their scoped helpers) over the
// live DOM, the document's active RuleSets and the concrete
// ElementRuleCollector. As in Blink, MatchAllRules and its helpers call the
// element's one ElementRuleCollector directly; each call carries its
// MatchRequest (RuleSetGroup, scope, ScopedStyleResolver).
#![allow(non_snake_case)]

use style_contracts::style_document::{StyleNodeState, StyleRelation};
use super::*;
use style_parser::css_property_value_set::RulePropertySetRef;

use crate::element_rule_collector::{
    ElementRuleCollector, ImplicitScopeRoots, MatchRequest, ScopedStyleResolver,
};
use matching::part_names::PartNames;
use style_sheets::active_style_sheets::ActiveStyleSheet;
use style_sheets::cascade_layer_map::CascadeLayerMap;

mod counter_style_map;
use counter_style_map::CounterStyleMap;
mod page;
pub use page::{PageMarginSlotFor, PageStyleRequest};

/// One active stylesheet's RuleSet plus the exact element that owns an
/// implicit @scope for that CSSStyleSheet client. Keeping the trigger beside
/// the RuleSet preserves ScopedStyleResolver::ImplicitScopeTrigger.
#[derive(Clone)]
pub struct ActiveStyleSheetRuleSet {
    pub rule_set: Rc<RuleSet>,
    pub implicit_scope_trigger: Option<usize>,
    pub sheet_identity: u64,
    pub sheet_revision: u64,
    /// TreeScope whose ScopedStyleResolver owns this CSSStyleSheet. `None` is
    /// the document scope.
    pub tree_scope_root: Option<usize>,
}

impl ActiveStyleSheetRuleSet {
    pub fn plain(rule_set: Rc<RuleSet>) -> Self {
        Self {
            rule_set,
            implicit_scope_trigger: None,
            sheet_identity: 0,
            sheet_revision: 0,
            tree_scope_root: None,
        }
    }
}

pub use matching::retained_rule_signature::MatchedRuleIdentity;

// cpp: ScopedStyleResolver::RebuildCascadeLayerMap / rule_set_groups_
// (scoped_style_resolver.h:60-160). Blink's ScopedStyleResolver retains the
// RuleSetGroups and CascadeLayerMap of its TreeScope's active sheets across
// style recalcs; this cache retains the same immutable preparation for each
// exact list of active RuleSets and origin. Live selector, container, scope
// activation and match-result state stay in the element's collector; each
// CollectMatching* call reads this state through its MatchRequest.
#[derive(Default)]
pub struct ScopedRuleCollectionCache {
    entries: RefCell<Vec<Rc<ScopedRuleCollection>>>,
    // cpp: TreeScope::GetScopedStyleResolver (tree_scope.h) is a member
    // read: Blink keeps each TreeScope's ScopedStyleResolver on the scope.
    // Rechrom's per-element resolver would otherwise filter the active
    // author list and compare it against `entries` for every element; this
    // remembers the answer per (active author list, TreeScope root). The
    // retained list `Rc` pins the identity, and the filter is a pure
    // function of the list and the root.
    by_scope: RefCell<Vec<ScopeCollectionEntry>>,
}

struct ScopeCollectionEntry {
    author_rule_sets: Rc<Vec<ActiveStyleSheetRuleSet>>,
    scope: usize,
    collection: Option<Rc<ScopedRuleCollection>>,
}

// cpp: ScopedStyleResolver (scoped_style_resolver.h:60-160): one TreeScope's
// active sheets, their RuleSetGroups and its ScopedStyleResolver state
// (cascade layer map, implicit @scope triggers).
pub(super) struct ScopedRuleCollection {
    origin: CascadeOrigin,
    inputs: Vec<ActiveStyleSheetRuleSet>,
    groups: Vec<RuleSetGroup>,
    resolver: ScopedStyleResolver,
    counter_styles: RefCell<Option<Rc<CounterStyleMap>>>,
}

impl ScopedRuleCollection {
    fn new(inputs: &[ActiveStyleSheetRuleSet], origin: CascadeOrigin) -> Self {
        let layers = (origin == CascadeOrigin::kAuthor).then(|| {
            let active = inputs
                .iter()
                .map(|input| ActiveStyleSheet::new(Rc::new(()), Some(input.rule_set.clone())))
                .collect::<Vec<_>>();
            Rc::new(CascadeLayerMap::new(&active))
        });
        let groups = inputs
            .chunks(RuleSetGroup::kRulesetsRoom)
            .enumerate()
            .map(|(index, chunk)| {
                let mut group = RuleSetGroup::new(index as u32);
                for input in chunk {
                    group.AddRuleSet(input.rule_set.clone());
                }
                group
            })
            .collect();
        let implicit_roots = ImplicitScopeRoots(
            inputs
                .iter()
                .map(|input| (input.rule_set.as_ref(), input.implicit_scope_trigger)),
        );
        Self {
            origin,
            inputs: inputs.to_vec(),
            groups,
            counter_styles: RefCell::default(),
            resolver: ScopedStyleResolver::new(layers, implicit_roots),
        }
    }

    // The matched rule's sheet identity: MatchedRule::StyleSheetIndex
    // addresses this scope's RuleSetGroups in active-sheet order.
    fn SheetIdentity(&self, style_sheet_index: usize) -> Option<(u64, u64)> {
        self.inputs
            .get(style_sheet_index)
            .map(|input| (input.sheet_identity, input.sheet_revision))
    }

    // cpp: scoped_style_resolver.cc:306-315 ScopedStyleResolver::
    // CollectMatchingElementScopeRules: one MatchRequest per RuleSetGroup,
    // ordinary rules and then, for an outer scope, ::part rules.
    fn CollectMatchingElementScopeRules(
        &self,
        collector: &mut ElementRuleCollector<'_, '_>,
        scope: usize,
        part_names: Option<&PartNames>,
    ) {
        for group in &self.groups {
            let request = MatchRequest::new(group, Some(scope), None, &self.resolver);
            collector.CollectMatchingRules(&request, None);
            if let Some(names) = part_names {
                collector.CollectMatchingPartPseudoRules(&request, Some(names));
            }
        }
    }

    // cpp: ScopedStyleResolver::CollectMatchingShadowHostRules.
    fn CollectMatchingShadowHostRules(
        &self,
        collector: &mut ElementRuleCollector<'_, '_>,
        scope: usize,
    ) {
        for group in &self.groups {
            let request = MatchRequest::new(group, Some(scope), None, &self.resolver);
            collector.CollectMatchingShadowHostRules(&request);
        }
    }

    // cpp: ScopedStyleResolver::CollectMatchingSlottedRules.
    fn CollectMatchingSlottedRules(&self, collector: &mut ElementRuleCollector<'_, '_>, scope: usize) {
        for group in &self.groups {
            let request = MatchRequest::new(group, Some(scope), None, &self.resolver);
            collector.CollectMatchingSlottedRules(&request);
        }
    }

    // cpp: ScopedStyleResolver::CollectMatchingPartPseudoRules.
    fn CollectMatchingPartPseudoRules(
        &self,
        collector: &mut ElementRuleCollector<'_, '_>,
        scope: usize,
        part_names: &PartNames,
    ) {
        for group in &self.groups {
            let request = MatchRequest::new(group, Some(scope), None, &self.resolver);
            collector.CollectMatchingPartPseudoRules(&request, Some(part_names));
        }
    }

    fn Matches(&self, inputs: &[ActiveStyleSheetRuleSet], origin: CascadeOrigin) -> bool {
        self.origin == origin
            && self.inputs.len() == inputs.len()
            && self.inputs.iter().zip(inputs).all(|(old, new)| {
                Rc::ptr_eq(&old.rule_set, &new.rule_set)
                    && old.implicit_scope_trigger == new.implicit_scope_trigger
                    && old.sheet_identity == new.sheet_identity
                    && old.sheet_revision == new.sheet_revision
                    && old.tree_scope_root == new.tree_scope_root
            })
    }
}

impl ScopedRuleCollectionCache {
    // More TreeScopes with author sheets than this are looked up through
    // `Prepare` without being remembered.
    const kMaxScopeEntries: usize = 64;

    fn ForScope(
        &self,
        author_rule_sets: &Rc<Vec<ActiveStyleSheetRuleSet>>,
        scope: usize,
    ) -> Option<Option<Rc<ScopedRuleCollection>>> {
        self.by_scope
            .borrow()
            .iter()
            .find(|entry| entry.scope == scope && Rc::ptr_eq(&entry.author_rule_sets, author_rule_sets))
            .map(|entry| entry.collection.clone())
    }

    fn RememberScope(
        &self,
        author_rule_sets: &Rc<Vec<ActiveStyleSheetRuleSet>>,
        scope: usize,
        collection: Option<Rc<ScopedRuleCollection>>,
    ) {
        let mut by_scope = self.by_scope.borrow_mut();
        // A new active author list replaces every remembered answer.
        by_scope.retain(|entry| Rc::ptr_eq(&entry.author_rule_sets, author_rule_sets));
        if by_scope.len() < Self::kMaxScopeEntries {
            by_scope.push(ScopeCollectionEntry {
                author_rule_sets: author_rule_sets.clone(),
                scope,
                collection,
            });
        }
    }

    fn Prepare(
        &self,
        inputs: &[ActiveStyleSheetRuleSet],
        origin: CascadeOrigin,
    ) -> (Rc<ScopedRuleCollection>, bool) {
        if let Some(prepared) = self
            .entries
            .borrow()
            .iter()
            .find(|entry| entry.Matches(inputs, origin))
        {
            return (prepared.clone(), true);
        }
        let prepared = Rc::new(ScopedRuleCollection::new(inputs, origin));
        self.entries.borrow_mut().push(prepared.clone());
        (prepared, false)
    }
}

/// cpp: CSSDefaultStyleSheets (css_default_style_sheets.h:44-223): the media-controls
/// UA sheets and the RuleSetGroupCache shared by every StyleResolver of a
/// style-update batch, plus the empty RuleSet returned for absent optional
/// UA sheets. The sheet owner releases it when rule-set pointers change.
pub struct CSSDefaultStyleSheets {
    empty_rules: Rc<RuleSet>,
    media_controls_rules: Rc<RuleSet>,
    media_controls_inputs: Rc<Vec<ActiveStyleSheetRuleSet>>,
    forced_colors_media_controls_rules: Rc<RuleSet>,
    // cpp: CSSDefaultStyleSheets::RuleSetGroupCache (style_resolver.cc:1158-1248).
    ua_group_cache: RefCell<Vec<(u32, RuleSetGroup)>>,
    // cpp: StyleResolver::initial_style_ (style_resolver.h:421,
    // style_resolver.cc:2352-2357). Blink's document-lifetime StyleResolver
    // creates its initial style once; Rechrom binds a StyleResolver per
    // element, so the batch keeps it, keyed by the initial zoom
    // (CreateInitialStyle's only input, style_resolver.cc:2380-2384).
    initial_style: RefCell<Option<(u32, Persistent<ComputedStyle>)>>,
    // The empty ScopedStyleResolver of a UA RuleSetGroup MatchRequest
    // (style_resolver.cc:1214-1217,1240-1246): UA sheets have no TreeScope,
    // cascade layers or implicit @scope owners. One shared instance instead
    // of a fresh resolver (and its maps) per element.
    ua_scoped_resolver: ScopedStyleResolver,
}

impl Default for CSSDefaultStyleSheets {
    fn default() -> Self {
        Self {
            empty_rules: Rc::new(RuleSet::new()),
            media_controls_rules: Rc::new(RuleSet::new()),
            media_controls_inputs: Rc::new(Vec::new()),
            forced_colors_media_controls_rules: Rc::new(RuleSet::new()),
            ua_group_cache: RefCell::new(Vec::new()),
            initial_style: RefCell::new(None),
            ua_scoped_resolver: ScopedStyleResolver::Empty(),
        }
    }
}

impl CSSDefaultStyleSheets {
    // cpp: StyleResolver::InitialStyle (style_resolver.cc:2352-2357).
    pub(super) fn InitialStyle(&self, media: &MediaValuesCachedData) -> Persistent<ComputedStyle> {
        let zoom = InitialZoomFor(media).to_bits();
        let mut cached = self.initial_style.borrow_mut();
        if let Some((key, style)) = cached.as_ref() {
            if *key == zoom {
                return style.clone();
            }
        }
        let style = CreateInitialStyle(media);
        *cached = Some((zoom, style.clone()));
        style
    }

    /// The source media-controls loader supplies two compiled RuleSets from
    /// the same StyleSheetContents: screen and ua-forced-colors.
    pub fn ForMediaControls(
        normal: Option<ActiveStyleSheetRuleSet>,
        forced: Option<ActiveStyleSheetRuleSet>,
    ) -> Self {
        let mut sheets = Self::default();
        if let Some(input) = &normal {
            sheets.media_controls_rules = input.rule_set.clone();
        }
        if let Some(input) = &forced {
            sheets.forced_colors_media_controls_rules = input.rule_set.clone();
        }
        sheets.media_controls_inputs = Rc::new(normal.into_iter().chain(forced).collect());
        sheets
    }
}

// cpp: style_resolver.cc:676-679
struct UAShadowPseudoResult {
    use_parent_resolver: bool,
    cascade_style_attribute_in_parent_scope: bool,
}

// cpp: style_resolver.cc:154-174
fn IsPseudoElementWithUAStyle(pseudo_id: PseudoId) -> bool {
    matches!(
        pseudo_id,
        PseudoId::kPseudoIdMarker
            | PseudoId::kPseudoIdScrollButtonBlockStart
            | PseudoId::kPseudoIdScrollButtonInlineStart
            | PseudoId::kPseudoIdScrollButtonInlineEnd
            | PseudoId::kPseudoIdScrollButtonBlockEnd
            | PseudoId::kPseudoIdScrollMarker
            | PseudoId::kPseudoIdOverscrollAreaParent
            | PseudoId::kPseudoIdViewTransition
            | PseudoId::kPseudoIdViewTransitionGroup
            | PseudoId::kPseudoIdViewTransitionGroupChildren
            | PseudoId::kPseudoIdViewTransitionImagePair
            | PseudoId::kPseudoIdViewTransitionOld
            | PseudoId::kPseudoIdViewTransitionNew
            | PseudoId::kPseudoIdSkeleton
    )
}

// cpp: html/shadow/shadow_element_utils.cc:71-95. Only the six UA-shadow
// names Chromium promotes to a PseudoId; media-control names stay
// kPseudoIdNone.
pub(super) fn PseudoIdForShadowElementName(name: &str) -> PseudoId {
    match name {
        "-webkit-input-placeholder" => PseudoId::kPseudoIdPlaceholder,
        "-webkit-file-upload-button" => PseudoId::kPseudoIdFileSelectorButton,
        "details-content" => PseudoId::kPseudoIdDetailsContent,
        "permission-icon" => PseudoId::kPseudoIdPermissionIcon,
        "picker(select)" => PseudoId::kPseudoIdPickerSelect,
        "select-listbox" => PseudoId::kPseudoIdSelectListbox,
        _ => PseudoId::kPseudoIdNone,
    }
}

impl<'d> StyleResolver<'d, '_> {
    // ---- DOM facts StyleResolver reads from Element / TreeScope ----

    // cpp: Element::IsPseudoElement.
    pub(super) fn IsPseudoElement(&self, element: usize) -> bool {
        self.document.Query(element).PseudoElementFacts().is_some()
    }

    // cpp: PseudoElement::GetPseudoIdForStyling.
    pub(super) fn ElementPseudoIdForStyling(&self, element: usize) -> PseudoId {
        self.document
            .Query(element).PseudoElementFacts()
            .map_or(PseudoId::kPseudoIdNone, |facts| facts.pseudo_id)
    }

    // cpp: style_resolver.cc:254-259
    pub(super) fn UltimateOriginatingElementOrSelf(&self, element: usize) -> usize {
        if !self.IsPseudoElement(element) {
            element
        } else {
            self.document.Traverse(element, StyleRelation::UltimateOriginatingElement).First().unwrap_or(element)
        }
    }

    // cpp: Node::GetTreeScope; a TreeScope is identified by its root node.
    pub(super) fn TreeScopeOf(&self, node: usize) -> usize {
        self.document.TreeScopeRoot(node)
    }

    // cpp: TreeScope::ParentTreeScope.
    fn ParentTreeScope(&self, scope: usize) -> Option<usize> {
        self.document
            .Traverse(scope, StyleRelation::ShadowHost).First()
            .map(|host| self.document.TreeScopeRoot(host))
    }

    // cpp: TreeScope::GetScopedStyleResolver. A tree scope has a resolver
    // when it is the document or owns an active stylesheet; the resolver is
    // identified by its TreeScope root.
    fn ScopedStyleResolverFor(&self, scope: usize) -> Option<usize> {
        (scope == self.document.Root()
            || self
                .author_rule_sets
                .iter()
                .any(|input| input.tree_scope_root.unwrap_or(self.document.Root()) == scope))
        .then_some(scope)
    }

    // cpp: ShadowRoot::GetScopedStyleResolver.
    fn ShadowRootScopedStyleResolver(&self, root: usize) -> Option<usize> {
        let scope = self.document.TreeScopeRoot(root);
        self.author_rule_sets
            .iter()
            .any(|input| input.tree_scope_root.unwrap_or(self.document.Root()) == scope)
            .then_some(scope)
    }

    // cpp: ShadowRoot::IsUserAgent.
    fn ShadowRootIsUserAgent(&self, root: usize) -> bool {
        self.document.Query(root).ShadowRootMode() == Some(DOMShadowRootMode::kUserAgent)
    }

    // cpp: ShadowRoot::host.
    fn ShadowRootHost(&self, root: usize) -> usize {
        self.document
            .Traverse(root, StyleRelation::ShadowHost).First()
            .expect("retained ShadowRoot must have a host")
    }

    pub(super) fn IsHTMLElement(&self, element: usize) -> bool {
        self.document.Query(element).node.Namespace() == DOMNamespace::kHTML
    }

    pub(super) fn IsSVGElement(&self, element: usize) -> bool {
        self.document.Query(element).node.Namespace() == DOMNamespace::kSVG
    }

    // cpp: Node::IsStyledElement.
    pub(super) fn IsStyledElement(&self, element: usize) -> bool {
        self.document.Query(element).node.Type() == DOMNodeType::kElement
    }

    // cpp: Node::IsInShadowTree.
    pub(super) fn IsInShadowTree(&self, element: usize) -> bool {
        self.document.ContainingShadowRoot(element).is_some()
    }

    // cpp: Element::ShadowPseudoId.
    pub(super) fn ShadowPseudoId(&self, element: usize) -> &'d str {
        self.document.Query(element).ShadowPseudoId().unwrap_or("")
    }

    // cpp: Element::GetPart / DOMTokenList::TokenSet. The `part` attribute
    // is split on ASCII whitespace.
    fn GetPart(&self, element: usize) -> Option<PartNames> {
        self.document
            .Query(element).node
            .FindAttribute("part")
            .filter(|attribute| attribute.namespace_uri.is_empty())
            .map(|attribute| {
                PartNames::FromNames(
                    attribute
                        .value
                        .split(|character| {
                            matches!(character, '\t' | '\n' | '\u{000c}' | '\r' | ' ')
                        })
                        .filter(|name| !name.is_empty())
                        .map(AtomicString::from_str),
                )
            })
    }

    // cpp: style_resolver.cc:401-407. `request_pseudo_id` is
    // collector->GetPseudoId(): the StyleRequest's pseudo id
    // (StyleResolverState::pseudo_id). It is read from the state because the
    // collector matches ::placeholder as its UA-shadow element with an
    // element request (see RuleMatchingElement).
    fn GetPseudoId(&self, element: usize, request_pseudo_id: PseudoId) -> PseudoId {
        if self.IsPseudoElement(element) {
            return self.ElementPseudoIdForStyling(element);
        }
        request_pseudo_id
    }

    // ---- Shared UA declarations (style_resolver.cc:571-629) ----

    // cpp: style_resolver.cc:571-580
    fn LeftToRightDeclaration(&self) -> Option<RulePropertySetRef> {
        let declaration = self
            .declarations
            .left_to_right
            .first()?
            .get_or_init(|| self.NewMutableCSSPropertyValueSet(CSSParserMode::kHTMLQuirksMode));
        if self.PropertyValueSetIsEmpty(declaration) {
            self.SetLonghandProperty(declaration, CSSPropertyID::kDirection, CSSValueID::kLtr);
        }
        Some(Rc::clone(declaration))
    }

    // cpp: style_resolver.cc:582-591
    fn RightToLeftDeclaration(&self) -> Option<RulePropertySetRef> {
        let declaration = self
            .declarations
            .right_to_left
            .first()?
            .get_or_init(|| self.NewMutableCSSPropertyValueSet(CSSParserMode::kHTMLQuirksMode));
        if self.PropertyValueSetIsEmpty(declaration) {
            self.SetLonghandProperty(declaration, CSSPropertyID::kDirection, CSSValueID::kRtl);
        }
        Some(Rc::clone(declaration))
    }

    // cpp: style_resolver.cc:607-615
    pub(super) fn ForcedColorsUserAgentDeclarations(&self) -> Option<RulePropertySetRef> {
        let declaration = self
            .declarations
            .forced_colors
            .first()?
            .get_or_init(|| self.NewMutableCSSPropertyValueSet(CSSParserMode::kHTMLStandardMode));
        if self.PropertyValueSetIsEmpty(declaration) {
            self.SetProperty(
                declaration,
                CSSPropertyID::kColor,
                &css_values::wide(CSSValueID::kInherit)
                    .expect("inherit is a production CSSValue"),
                false,
            );
        }
        Some(Rc::clone(declaration))
    }

    // cpp: Element::InlineStyle. CSSParserImpl::
    // ParseInlineStyleDeclarationForElement (css_parser_impl.cc:370-387) uses
    // standard mode only for HTML elements outside quirks mode.
    pub(super) fn InlineStyle(&self, element: usize) -> Option<RulePropertySetRef> {
        self.document
            .Query(element).node
            .FindAttributeWithoutUpdate("style")?;
        let mode = if self.IsHTMLElement(element)
            && self.document.Query(self.document.Root()).DocumentInfo().mode != CompatibilityMode::kQuirks
        {
            CSSParserMode::kHTMLStandardMode
        } else {
            CSSParserMode::kHTMLQuirksMode
        };
        Some(self.declarations.Resolve(self.document, element, mode))
    }


    // ---- ElementRuleCollector setup and transfer ----

    // cpp: selector_checker.cc:3239-3247 MatchesUAShadowElement. ::placeholder is not a
    // virtual pseudo request: Blink styles the retained implementation element
    // in the text control's UA shadow tree, and the ElementRuleCollector
    // matches that element as a normal element (crossing kUAShadow to the
    // host for the originating compound). The outer StyleRequest still owns
    // the resulting pseudo style type. Returns the element and StyleRequest the
    // collector matches, or None when the placeholder element is missing.
    pub(super) fn RuleMatchingElement(
        &self,
        element: usize,
        request: &StyleRequest,
    ) -> Option<(usize, StyleRequest)> {
        if request.id != PseudoId::kPseudoIdPlaceholder {
            return Some((element, request.clone()));
        }
        let Some(placeholder) = self
            .document
            .Traverse(element, StyleRelation::InputPlaceholder).First()
        else {
            self.unsupported("base:missing-placeholder-ua-shadow-owner");
            return None;
        };
        Some((placeholder, StyleRequest::Element()))
    }

    // cpp: TreeScope::GetScopedStyleResolver for the TreeScope rooted at
    // `resolver`: its active author RuleSets with their retained
    // RuleSetGroups, cascade layer map and implicit @scope triggers. None when
    // the scope owns no active sheet (nothing to collect).
    fn ScopedRuleCollectionFor(&self, resolver: usize) -> Option<Rc<ScopedRuleCollection>> {
        ScopedRules(
            self.collaborators.rule_collections.as_ref(),
            &self.author_rule_sets,
            self.document.Root(),
            resolver,
        )
    }

    // cpp: CSSDefaultStyleSheets: the active UA sheet that owns `rules`.
    fn UserAgentSheetForRules(&self, rules: &Rc<RuleSet>) -> Option<&ActiveStyleSheetRuleSet> {
        std::iter::once(&self.html_user_agent_rules)
            .chain(self.collaborators.html_quirks_user_agent_rules.iter())
            .chain(self.collaborators.forced_colors_user_agent_rules.iter())
            .chain(self.collaborators.pseudo_element_user_agent_rules.iter())
            .chain(self.collaborators.fullscreen_user_agent_rules.iter())
            .chain(self.default_style_sheets.media_controls_inputs.iter())
            .chain(self.svg_user_agent_rules.iter())
            .chain(self.mathml_user_agent_rules.iter())
            .find(|input| Rc::ptr_eq(rules, &input.rule_set))
    }

    // cpp: style_resolver.cc:1214-1217,1240-1246: collector.CollectMatchingRules
    // over a UA RuleSetGroup. UA sheets have no TreeScope, cascade layers or
    // implicit @scope owners, so the request's ScopedStyleResolver is empty.
    fn CollectMatchingUARules(
        &self,
        collector: &mut ElementRuleCollector<'_, 'd>,
        group: &RuleSetGroup,
    ) -> usize {
        let scoped_resolver = &self.default_style_sheets.ua_scoped_resolver;
        collector.CollectMatchingRules(&MatchRequest::new(group, None, None, scoped_resolver), None);
        // The collector calls StyleEngine reports count groups with an active
        // UA sheet; absent optional sheets are the shared empty RuleSet.
        group
            .RuleSets()
            .iter()
            .any(|rules| self.UserAgentSheetForRules(rules).is_some()) as usize
    }

    // cpp: ElementRuleCollector::SortAndTransferMatchedRules. After the
    // transfer, StyleResolver records each matched rule's sheet identity and
    // the batch's metrics for StyleEngine; `sheet_for_index` maps a
    // MatchedRule::StyleSheetIndex to the active sheet the batch matched.
    fn SortAndTransferMatchedRules(
        &self,
        collector: &mut ElementRuleCollector<'_, 'd>,
        origin: CascadeOrigin,
        is_vtt_embedded_style: bool,
        collector_calls: usize,
        sheet_for_index: impl Fn(usize) -> Option<(u64, u64)>,
    ) {
        let _transfer_trace = ProfileStyleRules()
            .then(|| trace_event::span("style_match", "StyleResolver.TransferMatchedRules"));
        let first_result = collector.MatchedResult().GetMatchedProperties().len();
        collector.SortAndTransferMatchedRules(origin, is_vtt_embedded_style);
        let matched_rules = collector.MatchedRulesForTest();
        {
            let mut metrics = self.base_style_metrics.borrow_mut();
            metrics.collector_calls += collector_calls;
            metrics.selector_matches += matched_rules.len();
            metrics.transferred_property_sets +=
                collector.MatchedResult().GetMatchedProperties().len() - first_result;
        }
        self.matched_signatures
            .borrow_mut()
            .extend(matched_rules.iter().filter_map(|rule| {
                sheet_for_index(rule.StyleSheetIndex()).map(|(sheet_identity, sheet_revision)| {
                    (
                        MatchedRuleIdentity {
                            sheet_identity,
                            sheet_revision,
                            rule_identity: Rc::as_ptr(rule.Rule()) as usize,
                        },
                        rule.Specificity(),
                        rule.Proximity(),
                    )
                })
            }));
    }

    // SortAndTransferMatchedRules for an author batch over one scope's
    // RuleSetGroups; `passes` is the number of CollectMatching* calls per
    // group.
    fn SortAndTransferScopedRules(
        &self,
        collector: &mut ElementRuleCollector<'_, 'd>,
        scoped: Option<&ScopedRuleCollection>,
        passes: usize,
    ) {
        self.SortAndTransferMatchedRules(
            collector,
            CascadeOrigin::kAuthor,
            false,
            scoped.map_or(0, |scoped| scoped.groups.len() * passes),
            |index| scoped.and_then(|scoped| scoped.SheetIdentity(index)),
        );
    }

    // ---- StyleResolver rule matching ----

    // cpp: style_resolver.cc:661-674
    fn ScopedResolverFor(&self, element: usize) -> Option<usize> {
        let mut tree_scope = self.TreeScopeOf(element);
        if self.IsSVGElement(element) {
            if let Some(corresponding) = self.document.Traverse(element, StyleRelation::CorrespondingSVGElement).First() {
                tree_scope = self.TreeScopeOf(corresponding);
            }
        }
        if let Some(resolver) = self.ScopedStyleResolverFor(tree_scope) {
            debug_assert!(!self.document.Query(element).Has(StyleNodeState::Vtt));
            return Some(resolver);
        }
        None
    }

    // cpp: style_resolver.cc:681-713
    fn UAShadowPseudoCascading(&self, element: usize) -> UAShadowPseudoResult {
        let Some(tree_scope) = self.ParentTreeScope(self.TreeScopeOf(element)) else {
            return UAShadowPseudoResult {
                use_parent_resolver: false,
                cascade_style_attribute_in_parent_scope: false,
            };
        };
        let shadow_pseudo_id = self.ShadowPseudoId(element);
        let is_vtt = self.document.Query(element).Has(StyleNodeState::Vtt);
        if shadow_pseudo_id.is_empty() && !is_vtt {
            return UAShadowPseudoResult {
                use_parent_resolver: false,
                cascade_style_attribute_in_parent_scope: false,
            };
        }
        if self.ScopedStyleResolverFor(tree_scope).is_none() {
            return UAShadowPseudoResult {
                use_parent_resolver: true,
                cascade_style_attribute_in_parent_scope: false,
            };
        }
        let begins_with_dash = shadow_pseudo_id.starts_with('-');
        debug_assert!(
            shadow_pseudo_id.is_empty()
                || !begins_with_dash
                || shadow_pseudo_id.starts_with("-webkit-")
                || shadow_pseudo_id.starts_with("-internal-"),
            "shadow pseudo IDs should either begin with -webkit- or -internal- or not begin with a -"
        );
        UAShadowPseudoResult {
            use_parent_resolver: true,
            cascade_style_attribute_in_parent_scope: begins_with_dash,
        }
    }

    // cpp: style_resolver.cc:718-732
    fn MatchHostRules(&self, element: usize, collector: &mut ElementRuleCollector<'_, 'd>) {
        let resolver = self
            .document
            .Traverse(element, StyleRelation::ShadowRoot).First()
            .and_then(|root| self.ShadowRootScopedStyleResolver(root));
        let Some(resolver) = resolver else {
            return;
        };
        collector.ClearMatchedRules();
        collector.BeginAddingAuthorRulesForTreeScope(resolver);
        let scoped = self.ScopedRuleCollectionFor(resolver);
        if let Some(scoped) = &scoped {
            scoped.CollectMatchingShadowHostRules(collector, resolver);
        }
        self.SortAndTransferScopedRules(collector, scoped.as_deref(), 1);
    }

    // cpp: style_resolver.cc:737-769
    fn MatchSlottedRulesForUAHost(&self, element: usize, collector: &mut ElementRuleCollector<'_, 'd>) {
        if PseudoIdForShadowElementName(self.ShadowPseudoId(element)) == PseudoId::kPseudoIdNone {
            return;
        }
        let host = self.document.OwnerShadowHost(element);
        debug_assert!(host.is_some());
        self.MatchSlottedRules(
            host.expect("UA shadow pseudo requires a shadow host"),
            collector,
        );
    }

    // cpp: style_resolver.cc:775-802
    fn MatchSlottedRules(&self, element: usize, collector: &mut ElementRuleCollector<'_, 'd>) {
        self.MatchSlottedRulesForUAHost(element, collector);
        let mut resolvers = Vec::new();
        let Some(mut slot) = self.document.Traverse(element, StyleRelation::AssignedSlot).First() else {
            return;
        };
        loop {
            if let Some(resolver) = self.ScopedStyleResolverFor(self.TreeScopeOf(slot)) {
                resolvers.push((slot, resolver));
            }
            let Some(next_slot) = self.document.Traverse(slot, StyleRelation::AssignedSlot).First() else {
                break;
            };
            slot = next_slot;
        }
        for (slot, resolver) in resolvers.into_iter().rev() {
            let scope = self.TreeScopeOf(slot);
            collector.ClearMatchedRules();
            collector.BeginAddingAuthorRulesForTreeScope(scope);
            let scoped = self.ScopedRuleCollectionFor(resolver);
            if let Some(scoped) = &scoped {
                scoped.CollectMatchingSlottedRules(collector, scope);
            }
            self.SortAndTransferScopedRules(collector, scoped.as_deref(), 1);
        }
    }

    // cpp: style_resolver.cc:804-812. The VTT element itself is the handle on
    // its retained TextTrack.
    fn GetTextTrackFromElement(&self, element: usize) -> Option<usize> {
        let view = self.document.Query(element);
        if view.Has(StyleNodeState::Vtt) || view.Has(StyleNodeState::CueBackground) {
            return view.Has(StyleNodeState::HasTrack).then_some(element);
        }
        None
    }

    // cpp: StyleEngine::EnsureVTTOriginatingElement.
    fn EnsureVTTOriginatingElement(&self) -> usize {
        self.document
            .Traverse(self.document.Root(), StyleRelation::VTTOriginatingElement).First()
            .expect("VTT stylesheet producer prepares the original private originating element")
    }

    // cpp: style_resolver.cc:814-860. Each full RuleSetGroup is matched as
    // soon as it fills. VTT requests use no cascade layers
    // (ContextWithStyleScopeFrame) and VTT sheets have no implicit @scope
    // owner, so their ScopedStyleResolver is empty.
    fn MatchVTTRules(&self, element: usize, collector: &mut ElementRuleCollector<'_, 'd>) {
        let Some(text_track) = self.GetTextTrackFromElement(element) else {
            return;
        };
        let scoped_resolver = ScopedStyleResolver::Empty();
        let mut started = false;
        let mut vtt_originating_element = None;
        // The group's RuleSets in StyleSheetIndex order, for the sheet
        // identities StyleEngine records.
        let mut rule_sets: Vec<Rc<RuleSet>> = Vec::new();
        let mut collector_calls = 0usize;
        let mut group_index = 0;
        let mut group = RuleSetGroup::new(group_index);
        group_index += 1;
        self.document.StyleSheets().VisitVTTStyleSheets(text_track,
            &mut |style: &Rc<cssom::CSSStyleSheet>| {
                if !started {
                    collector.ClearMatchedRules();
                    vtt_originating_element = Some(self.EnsureVTTOriginatingElement());
                    started = true;
                }
                // cpp: StyleEngine::RuleSetForSheet.
                let rules = self.vtt_style_sheets.RuleSetForSheet(style, self.media);
                rule_sets.push(rules.clone());
                group.AddRuleSet(rules);
                if group.IsFull() {
                    collector.CollectMatchingRules(
                        &MatchRequest::new(&group, None, vtt_originating_element, &scoped_resolver),
                        None,
                    );
                    collector_calls += 1;
                    group = RuleSetGroup::new(group_index);
                    group_index += 1;
                }
            },
        );
        if started {
            if !group.IsEmpty() {
                collector.CollectMatchingRules(
                    &MatchRequest::new(&group, None, vtt_originating_element, &scoped_resolver),
                    None,
                );
                collector_calls += 1;
            }
            self.SortAndTransferMatchedRules(
                collector,
                CascadeOrigin::kAuthor,
                true,
                collector_calls,
                |index| {
                    rule_sets.get(index).map(|rules| {
                        let input = self.vtt_style_sheets.InputForRules(rules);
                        (input.sheet_identity, input.sheet_revision)
                    })
                },
            );
        }
    }

    // cpp: style_resolver.cc:862-879. The ::part rules join the element
    // scope's batch over the same RuleSetGroups; returns the number of
    // collection passes added.
    fn MatchHostPartRules(
        &self,
        element: usize,
        scoped: &ScopedRuleCollection,
        scope: usize,
        collector: &mut ElementRuleCollector<'_, 'd>,
    ) -> usize {
        let Some(part) = self.GetPart(element) else {
            return 0;
        };
        if part.Len() == 0 || !self.IsInShadowTree(element) {
            return 0;
        }
        if self
            .ScopedStyleResolverFor(self.TreeScopeOf(element))
            .is_none()
        {
            return 0;
        }
        scoped.CollectMatchingPartPseudoRules(collector, scope, &part);
        1
    }

    // cpp: style_resolver.cc:881-890
    fn MatchStyleAttribute(
        &self,
        element: usize,
        request_pseudo_id: PseudoId,
        collector: &mut ElementRuleCollector<'_, 'd>,
    ) {
        if self.IsStyledElement(element) && request_pseudo_id == PseudoId::kPseudoIdNone {
            if let Some(inline_style) = self.InlineStyle(element) {
                collector.AddElementStyleProperties(
                    Some(inline_style),
                    CascadeOrigin::kAuthor,
                    true,
                    true,
                );
            }
        }
    }

    // cpp: style_resolver.cc:894-915
    fn MatchElementScopeRules(
        &self,
        element: usize,
        request_pseudo_id: PseudoId,
        collector: &mut ElementRuleCollector<'_, 'd>,
    ) {
        let element_scope_resolver = self.ScopedResolverFor(element);
        let spr = self.UAShadowPseudoCascading(element);
        // ElementRuleCollector::ScopedRuleTreeScope: the element's own
        // TreeScope scopes the batch, also when an SVG <use> instance matches
        // the corresponding element's ScopedStyleResolver.
        let scope = self.TreeScopeOf(element);
        collector.BeginAddingAuthorRulesForTreeScope(scope);
        if let Some(element_scope_resolver) = element_scope_resolver {
            collector.ClearMatchedRules();
            let scoped = self.ScopedRuleCollectionFor(element_scope_resolver);
            let mut passes = 0;
            if let Some(scoped) = &scoped {
                scoped.CollectMatchingElementScopeRules(collector, scope, None);
                passes = 1 + self.MatchHostPartRules(element, scoped, scope, collector);
            }
            self.SortAndTransferScopedRules(collector, scoped.as_deref(), passes);
        }
        if !spr.cascade_style_attribute_in_parent_scope {
            self.MatchStyleAttribute(element, request_pseudo_id, collector);
        }
    }

    // cpp: style_resolver.cc:946-955 (local set_part_names lambda)
    fn SetPartNames(&self, element: usize, current_part_names: &mut Option<PartNames>) -> bool {
        if let Some(part) = self.GetPart(element) {
            if part.Len() != 0 && self.IsInShadowTree(element) {
                *current_part_names = Some(part);
                return true;
            }
        }
        *current_part_names = None;
        false
    }

    // cpp: style_resolver.cc:917-1032
    fn MatchOuterScopeRules(
        &self,
        matching_element: usize,
        request_pseudo_id: PseudoId,
        collector: &mut ElementRuleCollector<'_, 'd>,
    ) {
        #[derive(PartialEq, Eq)]
        enum MatchingState {
            kDone,
            kShadowPseudo,
            kPart,
            kPartAboveShadowPseudo,
        }
        let mut state = MatchingState::kDone;
        let mut current_part_names = None;
        let mut style_attribute_cascaded_in_parent_scope = false;
        if self.SetPartNames(matching_element, &mut current_part_names) {
            state = MatchingState::kPart;
        } else {
            let spr = self.UAShadowPseudoCascading(matching_element);
            if spr.use_parent_resolver {
                state = MatchingState::kShadowPseudo;
                style_attribute_cascaded_in_parent_scope =
                    spr.cascade_style_attribute_in_parent_scope;
            }
        }
        let mut owner_shadow_host = self.document.OwnerShadowHost(matching_element);
        while let Some(element) = owner_shadow_host {
            if state == MatchingState::kDone {
                break;
            }
            let tree_scope = self.TreeScopeOf(element);
            if let Some(resolver) = self.ScopedStyleResolverFor(tree_scope) {
                collector.ClearMatchedRules();
                collector.BeginAddingAuthorRulesForTreeScope(resolver);
                let scoped = self.ScopedRuleCollectionFor(resolver);
                if let Some(scoped) = &scoped {
                    if state == MatchingState::kPart {
                        scoped.CollectMatchingPartPseudoRules(
                            collector,
                            resolver,
                            current_part_names
                                .as_ref()
                                .expect("part state requires part names"),
                        );
                    } else {
                        scoped.CollectMatchingElementScopeRules(
                            collector,
                            resolver,
                            current_part_names.as_ref(),
                        );
                    }
                }
                self.SortAndTransferScopedRules(collector, scoped.as_deref(), 1);
                if style_attribute_cascaded_in_parent_scope {
                    self.MatchStyleAttribute(matching_element, request_pseudo_id, collector);
                }
            }
            if state == MatchingState::kShadowPseudo {
                assert!(current_part_names.is_none());
                style_attribute_cascaded_in_parent_scope = false;
                if self.SetPartNames(element, &mut current_part_names) {
                    state = MatchingState::kPartAboveShadowPseudo;
                } else {
                    state = MatchingState::kDone;
                }
            } else {
                assert!(current_part_names.is_some());
                if let Some(map) = self.document.Query(element).PartNamesMap().filter(|m| !m.IsEmpty()) {
                    current_part_names
                        .as_mut()
                        .expect("part state requires part names")
                        .PushMap(map);
                } else {
                    state = MatchingState::kDone;
                }
            }
            owner_shadow_host = self.document.OwnerShadowHost(element);
        }
    }

    // cpp: style_resolver.cc:1036-1039; h:341. ElementRuleCollector::
    // AddTryStyleProperties / AddTryTacticsStyleProperties read the
    // StyleRecalcContext's position-try set, which Rechrom does not carry yet.
    fn MatchPositionTryRules(&self, _collector: &mut ElementRuleCollector<'_, 'd>) {}

    // cpp: style_resolver.cc:1041-1051; h:342
    fn MatchAuthorRules(
        &self,
        element: usize,
        request_pseudo_id: PseudoId,
        collector: &mut ElementRuleCollector<'_, 'd>,
    ) {
        let originating_element = self.UltimateOriginatingElementOrSelf(element);
        self.MatchHostRules(originating_element, collector);
        self.MatchSlottedRules(originating_element, collector);
        self.MatchElementScopeRules(element, request_pseudo_id, collector);
        self.MatchOuterScopeRules(originating_element, request_pseudo_id, collector);
        self.MatchVTTRules(element, collector);
        self.MatchPositionTryRules(collector);
    }

    // cpp: style_resolver.cc:1053-1058; h:339. StyleEngine has no user
    // stylesheets, so ScopedStyleResolver::CollectMatchingUserRules adds none.
    fn MatchUserRules(&self, collector: &mut ElementRuleCollector<'_, 'd>) {
        collector.ClearMatchedRules();
        collector.SortAndTransferMatchedRules(CascadeOrigin::kUser, false);
    }

    // cpp: style_resolver.cc:1062-1074
    fn IsInMediaUAShadow(&self, element: usize) -> bool {
        let element = self.UltimateOriginatingElementOrSelf(element);
        let Some(mut root) = self.document.ContainingShadowRoot(element) else {
            return false;
        };
        if !self.ShadowRootIsUserAgent(root) {
            return false;
        }
        let outer_root = loop {
            let outer_root = root;
            let next_root = self
                .document
                .ContainingShadowRoot(self.ShadowRootHost(root));
            match next_root {
                Some(next_root) if self.ShadowRootIsUserAgent(next_root) => root = next_root,
                _ => break outer_root,
            }
        };
        self.document
            .Query(self.ShadowRootHost(outer_root)).Has(StyleNodeState::Media)
    }

    // cpp: CSSDefaultStyleSheets::DefaultSVGStyle etc. Supplemental UA sheets
    // are optional resources: an absent sheet contributes no rules, which is
    // still a complete typed cascade.
    fn DefaultStyleOrEmpty(&self, input: Option<&ActiveStyleSheetRuleSet>) -> Rc<RuleSet> {
        input.map_or_else(
            || self.default_style_sheets.empty_rules.clone(),
            |input| input.rule_set.clone(),
        )
    }

    // cpp: style_resolver.cc:1101-1156; h:410-413. Rechrom documents are
    // never view-source or JSON documents (kViewSourceUASheet and
    // kJSONUASheet), and no view transition is active
    // (kViewTransitionUASheet).
    fn ForEachUARulesForElement<F>(&self, element: usize, request_pseudo_id: PseudoId, mut func: F)
    where
        F: FnMut(Rc<RuleSet>, UASheetCacheKeyIndex),
    {
        if self.IsHTMLElement(element)
            || self.IsPseudoElement(element)
            || self.document.Query(element).Has(StyleNodeState::Vtt)
        {
            func(
                self.html_user_agent_rules.rule_set.clone(),
                UASheetCacheKeyIndex::kHTMLUASheet,
            );
        } else if self.IsSVGElement(element) {
            func(
                self.DefaultStyleOrEmpty(self.svg_user_agent_rules.as_ref()),
                UASheetCacheKeyIndex::kSVGUASheet,
            );
        } else if self.document.Query(element).node.Namespace() == DOMNamespace::kMathML {
            func(
                self.DefaultStyleOrEmpty(self.mathml_user_agent_rules.as_ref()),
                UASheetCacheKeyIndex::kMathMLUASheet,
            );
        }
        if self.document.Query(self.document.Root()).DocumentInfo().has_fullscreen_elements {
            func(
                self.DefaultStyleOrEmpty(self.collaborators.fullscreen_user_agent_rules.as_ref()),
                UASheetCacheKeyIndex::kFullscreenUASheet,
            );
        }
        if self.document.Query(self.document.Root()).DocumentInfo().mode == CompatibilityMode::kQuirks {
            func(
                self.DefaultStyleOrEmpty(self.collaborators.html_quirks_user_agent_rules.as_ref()),
                UASheetCacheKeyIndex::kQuirksUASheet,
            );
        }
        if self.IsForcedColorsModeEnabled() {
            func(
                self.DefaultStyleOrEmpty(
                    self.collaborators.forced_colors_user_agent_rules.as_ref(),
                ),
                UASheetCacheKeyIndex::kForcedColorsUASheet,
            );
        }
        let pseudo_id = self.GetPseudoId(element, request_pseudo_id);
        if pseudo_id == PseudoId::kPseudoIdNone {
            return;
        }
        if IsPseudoElementWithUAStyle(pseudo_id) {
            if let Some(input) = self.collaborators.pseudo_element_user_agent_rules.as_ref() {
                func(
                    input.rule_set.clone(),
                    UASheetCacheKeyIndex::kPseudoElementUASheet,
                );
            }
        }
    }

    // cpp: style_resolver.cc:1158-1248; h:338
    fn MatchUARules(
        &self,
        element: usize,
        request_pseudo_id: PseudoId,
        collector: &mut ElementRuleCollector<'_, 'd>,
    ) {
        collector.SetMatchingUARules(true);
        let mut cache_key = 0u32;
        self.ForEachUARulesForElement(element, request_pseudo_id, |_, index| {
            cache_key |= 1 << index as u32;
        });
        let can_use_cache =
            (cache_key & (1 << UASheetCacheKeyIndex::kViewTransitionUASheet as u32)) == 0;
        let mut cache = self.default_style_sheets.ua_group_cache.borrow_mut();
        let rule_set_group_index = cache.iter().position(|(key, _)| *key == cache_key);
        let index = if rule_set_group_index.is_none() || !can_use_cache {
            let index = match rule_set_group_index {
                None => {
                    cache.push((cache_key, RuleSetGroup::new(0)));
                    cache.len() - 1
                }
                Some(index) => {
                    cache[index].1 = RuleSetGroup::new(0);
                    index
                }
            };
            self.ForEachUARulesForElement(element, request_pseudo_id, |rules, _| {
                cache[index].1.AddRuleSet(rules);
            });
            index
        } else {
            rule_set_group_index.expect("cache hit must have a group")
        };
        let rule_set_group = &cache[index].1;
        #[cfg(debug_assertions)]
        {
            let mut reference = RuleSetGroup::new(0);
            self.ForEachUARulesForElement(element, request_pseudo_id, |rules, _| {
                reference.AddRuleSet(rules);
            });
            debug_assert_eq!(rule_set_group.RuleSets().len(), reference.RuleSets().len());
            debug_assert!(rule_set_group
                .RuleSets()
                .iter()
                .zip(reference.RuleSets())
                .all(|(a, b)| Rc::ptr_eq(a, b)));
        }
        if !rule_set_group.IsEmpty() {
            collector.ClearMatchedRules();
            let collector_calls = self.CollectMatchingUARules(collector, rule_set_group);
            self.SortAndTransferMatchedRules(
                collector,
                CascadeOrigin::kUserAgent,
                false,
                collector_calls,
                |index| {
                    rule_set_group
                        .RuleSets()
                        .get(index)
                        .and_then(|rules| self.UserAgentSheetForRules(rules))
                        .map(|input| (input.sheet_identity, input.sheet_revision))
                },
            );
        }
        drop(cache);
        if self.IsInMediaUAShadow(element) {
            let rule_set = if self.IsForcedColorsModeEnabled() {
                self.default_style_sheets
                    .forced_colors_media_controls_rules
                    .clone()
            } else {
                self.default_style_sheets.media_controls_rules.clone()
            };
            {
                let mut cache_key = self.media_controls_cache_key_.borrow_mut();
                if !cache_key
                    .as_ref()
                    .is_some_and(|key| Rc::ptr_eq(key, &rule_set))
                {
                    let mut group = RuleSetGroup::new(0);
                    group.AddRuleSet(rule_set.clone());
                    *self.media_controls_cached_rule_set_group_.borrow_mut() = group;
                    *cache_key = Some(rule_set);
                }
            }
            collector.ClearMatchedRules();
            let group = self.media_controls_cached_rule_set_group_.borrow();
            let collector_calls = self.CollectMatchingUARules(collector, &group);
            self.SortAndTransferMatchedRules(
                collector,
                CascadeOrigin::kUserAgent,
                false,
                collector_calls,
                |index| {
                    group
                        .RuleSets()
                        .get(index)
                        .and_then(|rules| self.UserAgentSheetForRules(rules))
                        .map(|input| (input.sheet_identity, input.sheet_revision))
                },
            );
        }
        collector.SetMatchingUARules(false);
    }

    // cpp: style_resolver.cc:1250-1276; h:340
    fn MatchPresentationalHints(
        &self,
        state: &StyleResolverState,
        collector: &mut ElementRuleCollector<'_, 'd>,
    ) {
        let element = state.element;
        let view = self.document.Query(element);
        if view.node.Type() == DOMNodeType::kElement && !state.pseudo {
            let properties = self.PresentationAttributeStyle(element);
            collector.AddElementStyleProperties(
                properties,
                CascadeOrigin::kAuthorPresentationalHint,
                true,
                false,
            );
            let additional_properties = self.AdditionalPresentationAttributeStyle(element);
            collector.AddElementStyleProperties(
                additional_properties,
                CascadeOrigin::kAuthorPresentationalHint,
                true,
                false,
            );
            if const { CSS_REGISTRY.HasCanonical(CSSPropertyID::kDirection) }
                && view.node.Namespace() == DOMNamespace::kHTML
                && view.Has(StyleNodeState::DirectionAuto)
            {
                let direction =
                    if view.CachedDirectionality() == TextDirection::kLtr {
                        self.LeftToRightDeclaration()
                    } else {
                        self.RightToLeftDeclaration()
                    };
                collector.AddElementStyleProperties(
                    direction,
                    CascadeOrigin::kAuthorPresentationalHint,
                    true,
                    false,
                );
            }
        }
    }

    // cpp: style_resolver.cc:1279-1313; h:343-345. SVGElement::
    // AnimatedSMILStyleProperties has no Rechrom owner, so the SMIL
    // declarations ApplyBaseStyleNoCache would include are absent.
    pub(super) fn MatchAllRules(
        &self,
        state: &StyleResolverState,
        collector: &mut ElementRuleCollector<'_, 'd>,
    ) {
        let _trace = trace_event::span("style_match", "StyleResolver.MatchAllRules");
        let element = state.element;
        // collector.GetPseudoId() before the ::placeholder matching swap:
        // ApplyBaseStyleNoCache sets the pseudo-element request only for an
        // element that is not itself a PseudoElement.
        let request_pseudo_id = if self.IsPseudoElement(element) {
            PseudoId::kPseudoIdNone
        } else {
            state.pseudo_id
        };
        let candidates_before = collector.CandidatesConsidered();
        self.MatchUARules(element, request_pseudo_id, collector);
        self.MatchUserRules(collector);
        // Only the conversion to author hints depends on CSS properties.
        // Attribute selectors and DOM directionality still run in the base.
        if const { CSS_REGISTRY.HasProperties() } {
            self.MatchPresentationalHints(state, collector);
        }
        self.MatchAuthorRules(element, request_pseudo_id, collector);
        if self.IsStyledElement(element) && !state.pseudo {
            collector.BeginAddingAuthorRulesForTreeScope(self.TreeScopeOf(element));
        }
        self.base_style_metrics.borrow_mut().candidates_considered +=
            collector.CandidatesConsidered() - candidates_before;
    }
}

// BROWSER_PROFILE_STYLE_RULES=1 adds the per-transfer rule-matching span.
fn ProfileStyleRules() -> bool {
    static PROFILE_RULES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PROFILE_RULES.get_or_init(|| {
        std::env::var_os("BROWSER_PROFILE_STYLE_RULES").is_some_and(|value| value == "1")
    })
}

// Page and element matching share the same document layer map and scope cache.
fn ScopedRules(
    cache: Option<&Rc<ScopedRuleCollectionCache>>,
    author: &Rc<Vec<ActiveStyleSheetRuleSet>>,
    root: usize,
    scope: usize,
) -> Option<Rc<ScopedRuleCollection>> {
    if let Some(remembered) = cache.and_then(|cache| cache.ForScope(author, scope)) {
        return remembered;
    }
    let inputs = author
        .iter()
        .filter(|input| input.tree_scope_root.unwrap_or(root) == scope)
        .cloned()
        .collect::<Vec<_>>();
    let collection = (!inputs.is_empty()).then(|| {
        let mut trace = trace_event::span("style_match", "StyleResolver.PrepareRuleCollection");
        let (prepared, cache_hit) = if let Some(cache) = cache {
            cache.Prepare(&inputs, CascadeOrigin::kAuthor)
        } else {
            (
                Rc::new(ScopedRuleCollection::new(&inputs, CascadeOrigin::kAuthor)),
                false,
            )
        };
        trace.set("cache_hit", cache_hit as u8 as f64);
        trace.set("rule_sets", inputs.len() as f64);
        prepared
    });
    if let Some(cache) = cache {
        cache.RememberScope(author, scope, collection.clone());
    }
    collection
}
