// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/css/resolver/style_resolver.cc:571-591,
// 661-1332 (rule matching: MatchUARules, MatchUserRules,
// MatchPresentationalHints, MatchAuthorRules and their scoped helpers) over the
// live DOM, the document's active RuleSets and the concrete
// ElementRuleCollector.
#![allow(non_snake_case)]

use super::*;

use crate::element_rule_collector::{
    ElementResolveContext, ElementRuleCollector, ImplicitScopeRoots, MatchRequest,
    ScopedStyleResolver, TreeScope,
};
use style_match::part_names::PartNames;
use style_sheets::active_style_sheets::ActiveStyleSheet;
use style_sheets::cascade_layer_map::CascadeLayerMap;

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

/// The identity of one matched style rule: its sheet and the rule owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MatchedRuleIdentity {
    pub sheet_identity: u64,
    pub sheet_revision: u64,
    pub rule_identity: usize,
}

// cpp: ScopedStyleResolver::RebuildCascadeLayerMap / rule_set_groups_
// (scoped_style_resolver.h:60-160). Blink's ScopedStyleResolver retains the
// RuleSetGroups and CascadeLayerMap of its TreeScope's active sheets across
// style recalcs; this cache retains the same immutable preparation for each
// exact list of active RuleSets and origin. Live selector, container, scope
// activation and match-result state stay in each collector.
#[derive(Default)]
pub struct ScopedRuleCollectionCache {
    entries: RefCell<Vec<Rc<ScopedRuleCollection>>>,
}

pub(super) struct ScopedRuleCollection {
    origin: CascadeOrigin,
    inputs: Vec<ActiveStyleSheetRuleSet>,
    groups: Vec<RuleSetGroup>,
    layers: Option<Rc<CascadeLayerMap>>,
    implicit_roots: Rc<std::collections::HashMap<usize, Vec<usize>>>,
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
        let implicit_roots = Rc::new(ImplicitScopeRoots(
            inputs
                .iter()
                .map(|input| (input.rule_set.as_ref(), input.implicit_scope_trigger)),
        ));
        Self {
            origin,
            inputs: inputs.to_vec(),
            groups,
            layers,
            implicit_roots,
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

/// cpp: CSSDefaultStyleSheets (css_default_style_sheets.h): the media-controls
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
}

impl Default for CSSDefaultStyleSheets {
    fn default() -> Self {
        Self {
            empty_rules: Rc::new(RuleSet::new()),
            media_controls_rules: Rc::new(RuleSet::new()),
            media_controls_inputs: Rc::new(Vec::new()),
            forced_colors_media_controls_rules: Rc::new(RuleSet::new()),
            ua_group_cache: RefCell::new(Vec::new()),
        }
    }
}

impl CSSDefaultStyleSheets {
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

/// One deferred ElementRuleCollector pass recorded between
/// ClearMatchedRules and SortAndTransferMatchedRules.
#[derive(Clone)]
pub(super) enum PendingRulePass {
    Normal,
    Host,
    Slotted,
    Part(PartNames),
    ElementScope(Option<PartNames>),
}

/// StyleResolver's handle on the element's ElementRuleCollector.
///
/// Blink calls ScopedStyleResolver::CollectMatching*Rules on one
/// ElementRuleCollector that receives each MatchRequest directly. The
/// concrete ElementRuleCollector borrows the ScopedStyleResolver (cascade
/// layers and implicit scope roots of the RuleSets being matched) and the
/// MatchResult for its whole lifetime, and its StyleSheetIndex addresses the
/// prepared RuleSetGroups. So the collection requests of one
/// ClearMatchedRules..SortAndTransferMatchedRules batch are recorded here and
/// run, in the same order, on one ElementRuleCollector built over that
/// batch's prepared rule collection when the batch is transferred.
pub(super) struct PendingRuleCollector {
    pub(super) element: usize,
    pub(super) result: Rc<RefCell<MatchResult>>,
    pending_inputs: Vec<ActiveStyleSheetRuleSet>,
    pending_passes: Vec<PendingRulePass>,
    vtt_origin: Option<usize>,
    scope: Option<usize>,
    matching_ua: bool,
    pub(super) pseudo: StyleRequest,
    recalc: StyleRecalcContext,
    inside_link: EInsideLink,
}

impl PendingRuleCollector {
    pub(super) fn new(
        element: usize,
        result: Rc<RefCell<MatchResult>>,
        recalc: StyleRecalcContext,
        inside_link: EInsideLink,
    ) -> Self {
        Self {
            element,
            result,
            pending_inputs: Vec::new(),
            pending_passes: Vec::new(),
            vtt_origin: None,
            scope: None,
            matching_ua: false,
            pseudo: StyleRequest::Element(),
            recalc,
            inside_link,
        }
    }

    // cpp: ElementRuleCollector::SetPseudoElementStyleRequest.
    pub(super) fn SetPseudoElementStyleRequest(&mut self, request: &StyleRequest) {
        self.pseudo = request.clone();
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

impl<'d> StyleResolver<'d> {
    // ---- DOM facts StyleResolver reads from Element / TreeScope ----

    // cpp: Element::IsPseudoElement.
    pub(super) fn IsPseudoElement(&self, element: usize) -> bool {
        self.document.PseudoElementFacts(element).is_some()
    }

    // cpp: PseudoElement::GetPseudoIdForStyling.
    pub(super) fn ElementPseudoIdForStyling(&self, element: usize) -> PseudoId {
        self.document
            .PseudoElementFacts(element)
            .map_or(PseudoId::kPseudoIdNone, |facts| facts.pseudo_id)
    }

    // cpp: style_resolver.cc:254-259
    pub(super) fn UltimateOriginatingElementOrSelf(&self, element: usize) -> usize {
        if !self.IsPseudoElement(element) {
            element
        } else {
            self.document.UltimateOriginatingElement(element)
        }
    }

    // cpp: Node::GetTreeScope; a TreeScope is identified by its root node.
    pub(super) fn TreeScopeOf(&self, node: usize) -> usize {
        self.document.TreeScopeRoot(node)
    }

    // cpp: TreeScope::ParentTreeScope.
    fn ParentTreeScope(&self, scope: usize) -> Option<usize> {
        self.document
            .ShadowHost(scope)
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
        self.document.ShadowRootMode(root) == Some(DOMShadowRootMode::kUserAgent)
    }

    // cpp: ShadowRoot::host.
    fn ShadowRootHost(&self, root: usize) -> usize {
        self.document
            .ShadowHost(root)
            .expect("retained ShadowRoot must have a host")
    }

    pub(super) fn IsHTMLElement(&self, element: usize) -> bool {
        self.document.Node(element).Namespace() == DOMNamespace::kHTML
    }

    pub(super) fn IsSVGElement(&self, element: usize) -> bool {
        self.document.Node(element).Namespace() == DOMNamespace::kSVG
    }

    // cpp: Node::IsStyledElement.
    pub(super) fn IsStyledElement(&self, element: usize) -> bool {
        self.document.Node(element).Type() == DOMNodeType::kElement
    }

    // cpp: Node::IsInShadowTree.
    pub(super) fn IsInShadowTree(&self, element: usize) -> bool {
        self.document.ContainingShadowRoot(element).is_some()
    }

    // cpp: Element::ShadowPseudoId.
    pub(super) fn ShadowPseudoId(&self, element: usize) -> &'d str {
        self.document.ShadowPseudoId(element).unwrap_or("")
    }

    // cpp: Element::GetPart / DOMTokenList::TokenSet. The `part` attribute
    // is split on ASCII whitespace.
    fn GetPart(&self, element: usize) -> Option<PartNames> {
        self.document
            .Node(element)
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

    // cpp: style_resolver.cc:401-407
    fn GetPseudoId(&self, element: usize, collector: Option<&PendingRuleCollector>) -> PseudoId {
        if self.IsPseudoElement(element) {
            return self.ElementPseudoIdForStyling(element);
        }
        collector.map_or(PseudoId::kPseudoIdNone, |collector| collector.pseudo.id)
    }

    // ---- Shared UA declarations (style_resolver.cc:571-629) ----

    // cpp: style_resolver.cc:571-580
    fn LeftToRightDeclaration(&self) -> Rc<Rc<CSSPropertyValueSetRuleHandle>> {
        let declaration = self
            .declarations
            .left_to_right
            .get_or_init(|| self.NewMutableCSSPropertyValueSet(CSSParserMode::kHTMLQuirksMode));
        if self.PropertyValueSetIsEmpty(declaration) {
            self.SetLonghandProperty(declaration, CSSPropertyID::kDirection, CSSValueID::kLtr);
        }
        Rc::clone(declaration)
    }

    // cpp: style_resolver.cc:582-591
    fn RightToLeftDeclaration(&self) -> Rc<Rc<CSSPropertyValueSetRuleHandle>> {
        let declaration = self
            .declarations
            .right_to_left
            .get_or_init(|| self.NewMutableCSSPropertyValueSet(CSSParserMode::kHTMLQuirksMode));
        if self.PropertyValueSetIsEmpty(declaration) {
            self.SetLonghandProperty(declaration, CSSPropertyID::kDirection, CSSValueID::kRtl);
        }
        Rc::clone(declaration)
    }

    // cpp: style_resolver.cc:607-615
    pub(super) fn ForcedColorsUserAgentDeclarations(&self) -> Rc<Rc<CSSPropertyValueSetRuleHandle>> {
        let declaration = self
            .declarations
            .forced_colors
            .get_or_init(|| self.NewMutableCSSPropertyValueSet(CSSParserMode::kHTMLStandardMode));
        if self.PropertyValueSetIsEmpty(declaration) {
            self.SetProperty(
                declaration,
                CSSPropertyID::kColor,
                &production_css_value::wide(CSSValueID::kInherit)
                    .expect("inherit is a production CSSValue"),
                false,
            );
        }
        Rc::clone(declaration)
    }

    // cpp: Element::InlineStyle. CSSParserImpl::
    // ParseInlineStyleDeclarationForElement (css_parser_impl.cc:370-387) uses
    // standard mode only for HTML elements outside quirks mode.
    pub(super) fn InlineStyle(&self, element: usize) -> Option<Rc<Rc<CSSPropertyValueSetRuleHandle>>> {
        self.document
            .Node(element)
            .FindAttributeWithoutUpdate("style")?;
        let mode = if self.IsHTMLElement(element)
            && self.document.GetCompatibilityMode() != CompatibilityMode::kQuirks
        {
            CSSParserMode::kHTMLStandardMode
        } else {
            CSSParserMode::kHTMLQuirksMode
        };
        Some(self.declarations.Resolve(self.document, element, mode))
    }

    // ---- ElementRuleCollector operations ----

    // cpp: ElementRuleCollector::ClearMatchedRules.
    pub(super) fn ClearMatchedRules(&self, collector: &mut PendingRuleCollector) {
        collector.vtt_origin = None;
        collector.pending_inputs.clear();
        collector.pending_passes.clear();
    }

    // cpp: ElementRuleCollector::BeginAddingAuthorRulesForTreeScope. Keep
    // MatchResult's tree-scope table in lockstep with Chromium's call: inline
    // style can be the only author input.
    pub(super) fn BeginAddingAuthorRulesForTreeScope(
        &self,
        collector: &mut PendingRuleCollector,
        scope: usize,
    ) {
        collector.scope = Some(scope);
        collector
            .result
            .borrow_mut()
            .BeginAddingAuthorRulesForTreeScope(Rc::new(TreeScope(scope)));
    }

    // The RuleSets owned by the ScopedStyleResolver of `resolver`'s TreeScope.
    fn AddScopedRuleSets(&self, resolver: usize, collector: &mut PendingRuleCollector) {
        if collector.pending_inputs.is_empty() {
            collector.pending_inputs.extend(
                self.author_rule_sets
                    .iter()
                    .filter(|input| {
                        input.tree_scope_root.unwrap_or(self.document.Root()) == resolver
                    })
                    .cloned(),
            );
        }
    }

    // cpp: ScopedStyleResolver::CollectMatchingShadowHostRules.
    fn CollectMatchingShadowHostRules(&self, resolver: usize, collector: &mut PendingRuleCollector) {
        self.AddScopedRuleSets(resolver, collector);
        collector.pending_passes.push(PendingRulePass::Host);
    }

    // cpp: ScopedStyleResolver::CollectMatchingSlottedRules.
    fn CollectMatchingSlottedRules(&self, resolver: usize, collector: &mut PendingRuleCollector) {
        self.AddScopedRuleSets(resolver, collector);
        collector.pending_passes.push(PendingRulePass::Slotted);
    }

    // cpp: ScopedStyleResolver::CollectMatchingPartPseudoRules.
    fn CollectMatchingPartPseudoRules(
        &self,
        resolver: usize,
        collector: &mut PendingRuleCollector,
        names: &PartNames,
    ) {
        self.AddScopedRuleSets(resolver, collector);
        collector
            .pending_passes
            .push(PendingRulePass::Part(names.clone()));
    }

    // cpp: ScopedStyleResolver::CollectMatchingElementScopeRules.
    fn CollectMatchingElementScopeRules(
        &self,
        resolver: usize,
        collector: &mut PendingRuleCollector,
        names: Option<&PartNames>,
    ) {
        self.AddScopedRuleSets(resolver, collector);
        collector
            .pending_passes
            .push(PendingRulePass::ElementScope(names.cloned()));
    }

    // cpp: ElementRuleCollector::CollectMatchingRules over one MatchRequest.
    // The group's RuleSets are matched with their active-sheet owners.
    fn CollectMatchingRules(
        &self,
        collector: &mut PendingRuleCollector,
        group: &RuleSetGroup,
        vtt_originating_element: Option<usize>,
    ) {
        if let Some(origin) = vtt_originating_element {
            collector.vtt_origin = Some(origin);
            for rules in group.RuleSets() {
                collector
                    .pending_inputs
                    .push(self.vtt_style_sheets.InputForRules(rules));
            }
            if !group.RuleSets().is_empty() {
                collector.pending_passes.push(PendingRulePass::Normal);
            }
            return;
        }
        let scope_root = collector.scope;
        for rules in group.RuleSets() {
            if let Some(input) = std::iter::once(&self.html_user_agent_rules)
                .chain(self.collaborators.html_quirks_user_agent_rules.iter())
                .chain(self.collaborators.forced_colors_user_agent_rules.iter())
                .chain(self.collaborators.pseudo_element_user_agent_rules.iter())
                .chain(self.collaborators.fullscreen_user_agent_rules.iter())
                .chain(self.default_style_sheets.media_controls_inputs.iter())
                .chain(self.svg_user_agent_rules.iter())
                .chain(self.mathml_user_agent_rules.iter())
                .find(|input| Rc::ptr_eq(rules, &input.rule_set))
            {
                collector.pending_inputs.push(input.clone());
            } else if let Some(input) = self.author_rule_sets.iter().find(|input| {
                Rc::ptr_eq(rules, &input.rule_set)
                    && scope_root.is_none_or(|scope| {
                        input.tree_scope_root.unwrap_or(self.document.Root()) == scope
                    })
            }) {
                collector.pending_inputs.push(input.clone());
            }
        }
        if !group.RuleSets().is_empty() {
            collector.pending_passes.push(PendingRulePass::Normal);
        }
    }

    // cpp: ElementRuleCollector::SortAndTransferMatchedRules. Runs the
    // batch's recorded collection requests on one ElementRuleCollector over
    // the prepared rule collection, then transfers the sorted rules.
    pub(super) fn SortAndTransferMatchedRules(
        &self,
        collector: &mut PendingRuleCollector,
        origin: CascadeOrigin,
        is_vtt_embedded_style: bool,
    ) {
        if collector.pending_inputs.is_empty() {
            return;
        }
        static PROFILE_RULES: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let profile = *PROFILE_RULES.get_or_init(|| {
            std::env::var_os("BROWSER_PROFILE_STYLE_RULES").is_some_and(|value| value == "1")
        });
        let setup_trace =
            profile.then(|| browser_tracing::span("style_match", "StyleResolver.SetupCollector"));
        let mut preparation_trace =
            browser_tracing::span("style_match", "StyleResolver.PrepareRuleCollection");
        let (prepared, cache_hit) =
            if let Some(cache) = self.collaborators.rule_collections.as_ref() {
                cache.Prepare(&collector.pending_inputs, origin)
            } else {
                (
                    Rc::new(ScopedRuleCollection::new(&collector.pending_inputs, origin)),
                    false,
                )
            };
        preparation_trace.set("cache_hit", cache_hit as u8 as f64);
        preparation_trace.set("rule_sets", collector.pending_inputs.len() as f64);
        drop(preparation_trace);
        let scoped_resolver =
            ScopedStyleResolver::new(prepared.layers.clone(), prepared.implicit_roots.clone());
        let mut matching_element = collector.element;
        let mut matching_pseudo = collector.pseudo.clone();
        if collector.pseudo.id == PseudoId::kPseudoIdPlaceholder {
            let Some(placeholder) = self
                .document
                .UAShadowPseudoElement(collector.element, "-webkit-input-placeholder")
            else {
                self.unsupported("base:missing-placeholder-ua-shadow-owner");
                collector.pending_inputs.clear();
                collector.pending_passes.clear();
                return;
            };
            matching_element = placeholder;
            // ::placeholder is represented by an actual UA-shadow Element in
            // Blink. The outer StyleRequest still owns the resulting pseudo
            // style type; the nested ElementRuleCollector matches that actual
            // element as a normal element.
            matching_pseudo = StyleRequest::Element();
        }
        let context = ElementResolveContext::ForElement(matching_element);
        let recalc = collector.recalc.clone();
        let mut result = collector.result.borrow_mut();
        let first_result = result.GetMatchedProperties().len();
        let selector_filter = self
            .selector_backend
            .SelectorFilterForElement(context.Element());
        let mut actual = ElementRuleCollector::new(
            &self.selector_backend,
            &scoped_resolver,
            self.collaborators.container_runtime,
            &context,
            &recalc,
            &selector_filter,
            &mut result,
            collector.inside_link,
        );
        actual.SetPseudoElementStyleRequest(&matching_pseudo);
        actual.SetMatchingUARules(collector.matching_ua);
        drop(setup_trace);
        let mut matching_trace =
            profile.then(|| browser_tracing::span("style_match", "StyleResolver.MatchRuleBuckets"));
        let mut collector_calls = 0usize;
        for group in &prepared.groups {
            let scope = if is_vtt_embedded_style {
                None
            } else {
                collector.scope
            };
            let request = MatchRequest::new(group, scope, collector.vtt_origin);
            for pass in &collector.pending_passes {
                match pass {
                    PendingRulePass::Normal => actual.CollectMatchingRules(&request, None),
                    PendingRulePass::Host => actual.CollectMatchingShadowHostRules(&request),
                    PendingRulePass::Slotted => actual.CollectMatchingSlottedRules(&request),
                    PendingRulePass::Part(names) => {
                        actual.CollectMatchingPartPseudoRules(&request, Some(names))
                    }
                    PendingRulePass::ElementScope(names) => {
                        actual.CollectMatchingRules(&request, None);
                        if let Some(names) = names {
                            actual.CollectMatchingPartPseudoRules(&request, Some(names));
                        }
                    }
                }
                collector_calls += 1;
            }
        }
        let candidates_considered = actual.CandidatesConsidered();
        let selector_matches = actual.MatchedRulesForTest().len();
        if let Some(trace) = matching_trace.as_mut() {
            trace.set("node_index", context.Element() as f64);
            trace.set("candidates", candidates_considered as f64);
            trace.set("matches", selector_matches as f64);
            trace.set("collector_calls", collector_calls as f64);
        }
        drop(matching_trace);
        let _transfer_trace = profile
            .then(|| browser_tracing::span("style_match", "StyleResolver.TransferMatchedRules"));
        let inputs = &collector.pending_inputs[..];
        actual.SortAndTransferMatchedRules(origin, is_vtt_embedded_style);
        let transferred_property_sets =
            actual.MatchedResult().GetMatchedProperties().len() - first_result;
        {
            let mut metrics = self.base_style_metrics.borrow_mut();
            metrics.collector_calls += collector_calls;
            metrics.candidates_considered += candidates_considered;
            metrics.selector_matches += selector_matches;
            metrics.transferred_property_sets += transferred_property_sets;
        }
        self.matched_signatures.borrow_mut().extend(
            actual.MatchedRulesForTest().iter().filter_map(|rule| {
                inputs.get(rule.StyleSheetIndex()).map(|input| {
                    (
                        MatchedRuleIdentity {
                            sheet_identity: input.sheet_identity,
                            sheet_revision: input.sheet_revision,
                            rule_identity: Rc::as_ptr(rule.Rule()) as usize,
                        },
                        rule.Specificity(),
                        rule.Proximity(),
                    )
                })
            }),
        );
        drop(actual);
        drop(result);
        collector.pending_inputs.clear();
        collector.pending_passes.clear();
    }

    // cpp: ElementRuleCollector::AddElementStyleProperties.
    pub(super) fn AddElementStyleProperties(
        &self,
        collector: &mut PendingRuleCollector,
        properties: Option<&Rc<CSSPropertyValueSetRuleHandle>>,
        origin: CascadeOrigin,
        is_cacheable: bool,
        is_inline_style: bool,
    ) {
        let Some(properties) = properties else { return };
        let mut data = MatchedPropertiesData::default();
        data.origin = origin;
        data.set_is_inline_style(is_inline_style);
        collector
            .result
            .borrow_mut()
            .AddMatchedProperties(properties.clone(), None, data);
        if !is_cacheable {
            collector.result.borrow_mut().SetIsCacheable(false);
        }
    }

    // ---- StyleResolver rule matching ----

    // cpp: style_resolver.cc:661-674
    fn ScopedResolverFor(&self, element: usize) -> Option<usize> {
        let mut tree_scope = self.TreeScopeOf(element);
        if self.IsSVGElement(element) {
            if let Some(corresponding) = self.document.CorrespondingSVGElement(element) {
                tree_scope = self.TreeScopeOf(corresponding);
            }
        }
        if let Some(resolver) = self.ScopedStyleResolverFor(tree_scope) {
            debug_assert!(!self.document.IsVTTElement(element));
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
        let is_vtt = self.document.IsVTTElement(element);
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
    fn MatchHostRules(&self, element: usize, collector: &mut PendingRuleCollector) {
        let resolver = self
            .document
            .ShadowRoot(element)
            .and_then(|root| self.ShadowRootScopedStyleResolver(root));
        let Some(resolver) = resolver else {
            return;
        };
        self.ClearMatchedRules(collector);
        self.BeginAddingAuthorRulesForTreeScope(collector, resolver);
        self.CollectMatchingShadowHostRules(resolver, collector);
        self.SortAndTransferMatchedRules(collector, CascadeOrigin::kAuthor, false);
    }

    // cpp: style_resolver.cc:737-769
    fn MatchSlottedRulesForUAHost(&self, element: usize, collector: &mut PendingRuleCollector) {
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
    fn MatchSlottedRules(&self, element: usize, collector: &mut PendingRuleCollector) {
        self.MatchSlottedRulesForUAHost(element, collector);
        let mut resolvers = Vec::new();
        let Some(mut slot) = self.document.AssignedSlot(element) else {
            return;
        };
        loop {
            if let Some(resolver) = self.ScopedStyleResolverFor(self.TreeScopeOf(slot)) {
                resolvers.push((slot, resolver));
            }
            let Some(next_slot) = self.document.AssignedSlot(slot) else {
                break;
            };
            slot = next_slot;
        }
        for (slot, resolver) in resolvers.into_iter().rev() {
            self.ClearMatchedRules(collector);
            self.BeginAddingAuthorRulesForTreeScope(collector, self.TreeScopeOf(slot));
            self.CollectMatchingSlottedRules(resolver, collector);
            self.SortAndTransferMatchedRules(collector, CascadeOrigin::kAuthor, false);
        }
    }

    // cpp: style_resolver.cc:804-812. The VTT element itself is the handle on
    // its retained TextTrack.
    fn GetTextTrackFromElement(&self, element: usize) -> Option<usize> {
        if self.document.IsVTTElement(element) || self.document.IsVTTCueBackgroundBox(element) {
            return self.document.VTTHasTrack(element).then_some(element);
        }
        None
    }

    // cpp: StyleEngine::EnsureVTTOriginatingElement.
    fn EnsureVTTOriginatingElement(&self) -> usize {
        self.document
            .VTTOriginatingElementForStyle()
            .expect("VTT stylesheet producer prepares the original private originating element")
    }

    // cpp: style_resolver.cc:814-860
    fn MatchVTTRules(&self, element: usize, collector: &mut PendingRuleCollector) {
        let Some(text_track) = self.GetTextTrackFromElement(element) else {
            return;
        };
        let mut started = false;
        let mut vtt_originating_element = None;
        let mut group_index = 0;
        let mut group = RuleSetGroup::new(group_index);
        group_index += 1;
        self.document.VisitVTTStyleSheets(
            text_track,
            &mut |style: &Rc<cssom::CSSStyleSheet>| {
                if !started {
                    self.ClearMatchedRules(collector);
                    vtt_originating_element = Some(self.EnsureVTTOriginatingElement());
                    started = true;
                }
                // cpp: StyleEngine::RuleSetForSheet.
                let rules = self.vtt_style_sheets.RuleSetForSheet(style, self.media);
                group.AddRuleSet(rules);
                if group.IsFull() {
                    self.CollectMatchingRules(collector, &group, vtt_originating_element);
                    group = RuleSetGroup::new(group_index);
                    group_index += 1;
                }
            },
        );
        if started {
            if !group.IsEmpty() {
                self.CollectMatchingRules(collector, &group, vtt_originating_element);
            }
            self.SortAndTransferMatchedRules(collector, CascadeOrigin::kAuthor, true);
        }
    }

    // cpp: style_resolver.cc:862-879
    fn MatchHostPartRules(&self, element: usize, collector: &mut PendingRuleCollector) {
        let Some(part) = self.GetPart(element) else {
            return;
        };
        if part.Len() == 0 || !self.IsInShadowTree(element) {
            return;
        }
        if let Some(resolver) = self.ScopedStyleResolverFor(self.TreeScopeOf(element)) {
            self.CollectMatchingPartPseudoRules(resolver, collector, &part);
        }
    }

    // cpp: style_resolver.cc:881-890
    fn MatchStyleAttribute(&self, element: usize, collector: &mut PendingRuleCollector) {
        if self.IsStyledElement(element) && collector.pseudo.id == PseudoId::kPseudoIdNone {
            if let Some(inline_style) = self.InlineStyle(element) {
                self.AddElementStyleProperties(
                    collector,
                    Some(&inline_style),
                    CascadeOrigin::kAuthor,
                    true,
                    true,
                );
            }
        }
    }

    // cpp: style_resolver.cc:894-915
    fn MatchElementScopeRules(&self, element: usize, collector: &mut PendingRuleCollector) {
        let element_scope_resolver = self.ScopedResolverFor(element);
        let spr = self.UAShadowPseudoCascading(element);
        self.BeginAddingAuthorRulesForTreeScope(collector, self.TreeScopeOf(element));
        if let Some(element_scope_resolver) = element_scope_resolver {
            // ElementRuleCollector::ScopedRuleTreeScope only scopes the
            // collector's rule tree; the deferred batch carries the scope.
            self.ClearMatchedRules(collector);
            self.CollectMatchingElementScopeRules(element_scope_resolver, collector, None);
            self.MatchHostPartRules(element, collector);
            self.SortAndTransferMatchedRules(collector, CascadeOrigin::kAuthor, false);
        }
        if !spr.cascade_style_attribute_in_parent_scope {
            self.MatchStyleAttribute(element, collector);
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
    fn MatchOuterScopeRules(&self, matching_element: usize, collector: &mut PendingRuleCollector) {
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
                self.ClearMatchedRules(collector);
                self.BeginAddingAuthorRulesForTreeScope(collector, resolver);
                if state == MatchingState::kPart {
                    self.CollectMatchingPartPseudoRules(
                        resolver,
                        collector,
                        current_part_names
                            .as_ref()
                            .expect("part state requires part names"),
                    );
                } else {
                    self.CollectMatchingElementScopeRules(
                        resolver,
                        collector,
                        current_part_names.as_ref(),
                    );
                }
                self.SortAndTransferMatchedRules(collector, CascadeOrigin::kAuthor, false);
                if style_attribute_cascaded_in_parent_scope {
                    self.MatchStyleAttribute(matching_element, collector);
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
                if self.document.HasPartNamesMap(element) {
                    current_part_names
                        .as_mut()
                        .expect("part state requires part names")
                        .PushMap(
                            self.document
                                .PartNamesMap(element)
                                .expect("HasPartNamesMap guards PartNamesMap"),
                        );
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
    fn MatchPositionTryRules(&self, _collector: &mut PendingRuleCollector) {}

    // cpp: style_resolver.cc:1041-1051; h:342
    fn MatchAuthorRules(&self, element: usize, collector: &mut PendingRuleCollector) {
        let originating_element = self.UltimateOriginatingElementOrSelf(element);
        self.MatchHostRules(originating_element, collector);
        self.MatchSlottedRules(originating_element, collector);
        self.MatchElementScopeRules(element, collector);
        self.MatchOuterScopeRules(originating_element, collector);
        self.MatchVTTRules(element, collector);
        self.MatchPositionTryRules(collector);
    }

    // cpp: style_resolver.cc:1053-1058; h:339. StyleEngine has no user
    // stylesheets, so ScopedStyleResolver::CollectMatchingUserRules adds none.
    fn MatchUserRules(&self, collector: &mut PendingRuleCollector) {
        self.ClearMatchedRules(collector);
        self.SortAndTransferMatchedRules(collector, CascadeOrigin::kUser, false);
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
            .IsMediaElement(self.ShadowRootHost(outer_root))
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
    fn ForEachUARulesForElement<F>(
        &self,
        element: usize,
        collector: Option<&PendingRuleCollector>,
        mut func: F,
    ) where
        F: FnMut(Rc<RuleSet>, UASheetCacheKeyIndex),
    {
        if self.IsHTMLElement(element)
            || self.IsPseudoElement(element)
            || self.document.IsVTTElement(element)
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
        } else if self.document.Node(element).Namespace() == DOMNamespace::kMathML {
            func(
                self.DefaultStyleOrEmpty(self.mathml_user_agent_rules.as_ref()),
                UASheetCacheKeyIndex::kMathMLUASheet,
            );
        }
        if self.document.HasFullscreenElements() {
            func(
                self.DefaultStyleOrEmpty(self.collaborators.fullscreen_user_agent_rules.as_ref()),
                UASheetCacheKeyIndex::kFullscreenUASheet,
            );
        }
        if self.document.GetCompatibilityMode() == CompatibilityMode::kQuirks {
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
        let pseudo_id = self.GetPseudoId(element, collector);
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
    pub(super) fn MatchUARules(&self, element: usize, collector: &mut PendingRuleCollector) {
        collector.matching_ua = true;
        let mut cache_key = 0u32;
        self.ForEachUARulesForElement(element, Some(&*collector), |_, index| {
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
            self.ForEachUARulesForElement(element, Some(&*collector), |rules, _| {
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
            self.ForEachUARulesForElement(element, Some(&*collector), |rules, _| {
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
            self.ClearMatchedRules(collector);
            self.CollectMatchingRules(collector, rule_set_group, None);
            self.SortAndTransferMatchedRules(collector, CascadeOrigin::kUserAgent, false);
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
            self.ClearMatchedRules(collector);
            self.CollectMatchingRules(
                collector,
                &self.media_controls_cached_rule_set_group_.borrow(),
                None,
            );
            self.SortAndTransferMatchedRules(collector, CascadeOrigin::kUserAgent, false);
        }
        collector.matching_ua = false;
    }

    // cpp: style_resolver.cc:1250-1276; h:340
    fn MatchPresentationalHints(
        &self,
        state: &StyleResolverState,
        collector: &mut PendingRuleCollector,
    ) {
        let element = state.element;
        if self.IsStyledElement(element) && !state.pseudo {
            let properties = self.PresentationAttributeStyle(element);
            self.AddElementStyleProperties(
                collector,
                properties.as_deref(),
                CascadeOrigin::kAuthorPresentationalHint,
                true,
                false,
            );
            let additional_properties = self.AdditionalPresentationAttributeStyle(element);
            self.AddElementStyleProperties(
                collector,
                additional_properties.as_deref(),
                CascadeOrigin::kAuthorPresentationalHint,
                true,
                false,
            );
            if self.IsHTMLElement(element) && self.document.HasDirectionAuto(element) {
                let direction =
                    if self.document.CachedDirectionality(element) == TextDirection::kLtr {
                        self.LeftToRightDeclaration()
                    } else {
                        self.RightToLeftDeclaration()
                    };
                self.AddElementStyleProperties(
                    collector,
                    Some(&direction),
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
        collector: &mut PendingRuleCollector,
    ) {
        let _trace = browser_tracing::span("style_match", "StyleResolver.MatchAllRules");
        let element = state.element;
        self.MatchUARules(element, collector);
        self.MatchUserRules(collector);
        self.MatchPresentationalHints(state, collector);
        self.MatchAuthorRules(element, collector);
        if self.IsStyledElement(element) && !state.pseudo {
            self.BeginAddingAuthorRulesForTreeScope(collector, self.TreeScopeOf(element));
        }
    }
}
