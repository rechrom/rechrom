// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Pseudo-state roots and selector dependencies retained by the document.
use style_contracts::style_document::StyleNodeState;
use super::*;
use style_model::css_selector::{CSSSelector, PseudoTypeMap, RelationType};
use style_parser::css_selector_parser::{CSSSelectorParser, SelectorParserContext};

#[derive(Clone, Default)]
pub struct SelectorDependencies {
    pub(super) descendant: bool,
    pub(super) sibling: bool,
    pub(super) has: bool,
    pub(super) positional: bool,
    pub(super) reverse_positional: bool,
    pub(super) last: bool,
    pub(super) inline_selector: bool,
    pub(super) height_selector: bool,
    pub(super) depth_selector: bool,
    pub(super) alt_selector: bool,
    pub(super) title_selector: bool,
    pub(super) part: bool,
}

impl SelectorDependencies {
    pub fn Merge(&mut self, other: &Self) {
        self.descendant |= other.descendant;
        self.sibling |= other.sibling;
        self.has |= other.has;
        self.positional |= other.positional;
        self.reverse_positional |= other.reverse_positional;
        self.last |= other.last;
        self.inline_selector |= other.inline_selector;
        self.height_selector |= other.height_selector;
        self.depth_selector |= other.depth_selector;
        self.alt_selector |= other.alt_selector;
        self.title_selector |= other.title_selector;
        self.part |= other.part;
    }

    // cpp: RuleSet::AddRule / RuleInvalidationDataVisitor. Reuse parser-owned
    // selectors instead of serializing and reparsing a CSSOM selector string.
    pub fn ForParsedSheet(sheet: &style_sheets::parsed_style_sheet::ParsedStyleSheet) -> Self {
        let mut result = Self::default();
        for rule in &sheet.rules {
            result.AddList(rule.rule.Selectors());
        }
        for rule in &sheet.nested_declarations {
            result.AddList(rule.rule.InnerStyleRule().Selectors());
        }
        result
    }
    pub(super) fn AddList(&mut self, list: &style_model::css_selector_list::CSSSelectorList) {
        for complex in list.ComplexSelectors() {
            for selector in complex.SimpleSelectors() {
                self.Add(selector);
            }
        }
    }

    pub fn ForSheets(document: &StyleDocument, sheets: &[(Rc<CSSStyleSheet>, CascadeOrigin)]) -> Self {
        let context = SelectorParserContext {
            html: true,
            quirks: document.Query(document.Root()).DocumentInfo().mode
                == style_contracts::values::CompatibilityMode::kQuirks,
        };
        let mut result = Self::default();
        for (sheet, _) in sheets {
            for rule in &sheet.rules {
                for selector in CSSSelectorParser::ParseSelector(
                    &foundation::String::from(rule.selector_text.as_str()),
                    &context,
                ) {
                    result.Add(&selector);
                }
            }
        }
        result
    }
    pub(super) fn Add(&mut self, selector: &CSSSelector) {
        match selector.Relation() {
            RelationType::kDescendant
            | RelationType::kChild
            | RelationType::kRelativeDescendant
            | RelationType::kRelativeChild => self.descendant = true,
            RelationType::kDirectAdjacent
            | RelationType::kIndirectAdjacent
            | RelationType::kRelativeDirectAdjacent
            | RelationType::kRelativeIndirectAdjacent => self.sibling = true,
            _ => {}
        }
        use PseudoType::*;
        match selector.GetPseudoType() {
            kPseudoHas => self.has = true,
            kPseudoNthLastChild | kPseudoNthLastOfType => {
                self.positional = true;
                self.reverse_positional = true;
            }
            kPseudoLastChild | kPseudoLastOfType | kPseudoOnlyChild | kPseudoOnlyOfType => {
                self.positional = true;
                self.last = true;
            }
            kPseudoFirstChild | kPseudoFirstOfType | kPseudoNthChild | kPseudoNthOfType => {
                self.positional = true
            }
            // Form container state depends on descendants too.
            kPseudoHasDatalist => self.has = true,
            kPseudoLang | kPseudoDisabled | kPseudoEnabled => self.descendant = true,
            kPseudoPart => self.part = true,
            _ => {}
        }
        if selector.IsAttributeSelector() {
            let name = selector.Attribute().LocalName().Utf8();
            self.inline_selector |= name.eq_ignore_ascii_case("style");
            self.height_selector |= name.eq_ignore_ascii_case("height");
            self.depth_selector |= name.eq_ignore_ascii_case("depth");
            self.alt_selector |= name.eq_ignore_ascii_case("alt");
            self.title_selector |= name.eq_ignore_ascii_case("title");
        }
        if selector.GetPseudoType() == PseudoType::kPseudoParent {
            if let Some(parent) = selector.ParentRule() {
                self.AddList(parent);
            }
        }
        if let Some(list) = selector.SelectorList() {
            self.AddList(&list);
        }
    }
}

/// Recorded at mutation time and during the update. Recalc consumes the
/// batch only on success, so retries see the same pending interaction.
#[derive(Default)]
pub struct InteractionInvalidation {
    pub(super) nodes: HashSet<u64>,
    pub(super) subtrees: HashSet<u64>,
    pub(super) roots: PseudoTypeMap<HashSet<usize>>,
}

impl InteractionInvalidation {
    pub fn RecordFocusChange(
        &mut self,
        previous: Option<style_contracts::Element>,
        current: Option<style_contracts::Element>,
    ) {
        self.nodes.extend(
            [previous, current]
                .into_iter()
                .flatten()
                .map(style_contracts::Element::Id),
        );
    }

    pub fn clear(&mut self) {
        self.nodes.clear();
        self.subtrees.clear();
        self.roots.clear();
    }

    /// Production counterpart of StyleEngine::PseudoStateChangedForElement
    /// (style_engine.cc:1982-2021). The existing retained RuleSet/Pending-
    /// Invalidations stage consumes these roots with its compiled pseudo data.
    pub(super) fn PseudoStateChangedForElement(
        &mut self,
        document: &StyleDocument,
        id: u64,
        pseudo: PseudoType,
    ) {
        let Some(index) = document
            .FindNodeById(id)
            .filter(|&index| document.Query(index).Has(StyleNodeState::Connected))
        else {
            return;
        };
        self.nodes.insert(id);
        self.roots
            .get_or_insert_with(pseudo, HashSet::new)
            .insert(index);
    }

    // cpp: Element::SetHovered/SetActive/FocusWithinStateChanged and
    // AffectedByPseudoStateChange (element.cc:6880-6998,9140-9151,13146-13192).
    // SelectorChecker's retained flags select local and relational invalidation;
    // a state change on an unrelated ancestor does not dirty the document.
    pub fn RecordUserActionChange(
        &mut self,
        selectors: &RefCell<SelectorDocumentState>,
        rule_sets: ActiveRuleSets<'_>,
        document: &StyleDocument,
        id: u64,
        pseudo: PseudoType,
    ) {
        use matching::match_flags::MatchFlag;
        use matching::selector_checker::ElementInvalidationFlag as F;
        let Some(index) = document.FindNodeById(id) else {
            return;
        };
        let style = document
            .Query(index).style
            .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() });
        let selectors = selectors.borrow();
        let subject = selectors.SubjectMatchFlags(index);
        let (local, children, ancestors) = match pseudo {
            PseudoType::kPseudoHover => (
                style.is_none_or(|s| s.AffectedByHover() || s.HasEffectiveAppearance())
                    || subject & MatchFlag::kAffectedByHover as u8 != 0,
                Some(F::ChildrenOrSiblingsAffectedByHover),
                Some(F::AncestorsOrSiblingsAffectedByHoverInHas),
            ),
            PseudoType::kPseudoActive => (
                style.is_none_or(|s| s.AffectedByActive() || s.HasEffectiveAppearance())
                    || subject & MatchFlag::kAffectedByActive as u8 != 0,
                Some(F::ChildrenOrSiblingsAffectedByActive),
                Some(F::AncestorsOrSiblingsAffectedByActiveInHas),
            ),
            PseudoType::kPseudoDrag => (
                style.is_some_and(|s| s.AffectedByDrag())
                    || subject & MatchFlag::kAffectedByDrag as u8 != 0,
                Some(F::ChildrenOrSiblingsAffectedByDrag),
                None,
            ),
            PseudoType::kPseudoFocusWithin => (
                style.is_some_and(|s| s.AffectedByFocusWithin())
                    || subject & MatchFlag::kAffectedByFocusWithin as u8 != 0,
                Some(F::ChildrenOrSiblingsAffectedByFocusWithin),
                Some(F::AncestorsOrSiblingsAffectedByFocusInHas),
            ),
            PseudoType::kPseudoFocus => (
                true,
                Some(F::ChildrenOrSiblingsAffectedByFocus),
                Some(F::AncestorsOrSiblingsAffectedByFocusInHas),
            ),
            PseudoType::kPseudoFocusVisible => (
                true,
                Some(F::ChildrenOrSiblingsAffectedByFocusVisible),
                Some(F::AncestorsOrSiblingsAffectedByFocusVisibleInHas),
            ),
            _ => (true, None, None),
        };
        if local {
            self.nodes.insert(id);
            // Element::FocusStateChanged/FocusVisibleStateChanged/
            // FocusWithinStateChanged preserve kSubtreeStyleChange when the
            // same canonical style owns ::first-letter (element.cc:9065-9150).
            if matches!(
                pseudo,
                PseudoType::kPseudoFocus
                    | PseudoType::kPseudoFocusVisible
                    | PseudoType::kPseudoFocusWithin
                    | PseudoType::kPseudoDrag
            ) && style.is_some_and(|style| {
                style.HasPseudoElementStyle(
                    layout_style::style::computed_style_constants::PseudoId::kPseudoIdFirstLetter,
                )
            }) {
                self.subtrees.insert(id);
            }
        }
        let relational = children
            .into_iter()
            .chain(ancestors)
            .any(|flag| selectors.ElementHasInvalidationFlag(index, flag));
        // Scope activation uses the separate compiled scope dependency owner.
        let scoped = rule_sets
            .RuleSets()
            .any(|rules| rules.Features().scope_pseudo_states.contains(&pseudo));
        if relational || scoped {
            self.roots
                .get_or_insert_with(pseudo, HashSet::new)
                .insert(index);
        }
        if trace_event::enabled() {
            trace_event::instant(
                "style_invalidation",
                "StyleUserActionInvalidation",
                &[
                    ("node_id", id as f64),
                    ("pseudo", pseudo as u16 as f64),
                    ("local", local as u8 as f64),
                    ("relational", relational as u8 as f64),
                    ("scoped", scoped as u8 as f64),
                ],
            );
        }
    }
}

#[derive(Default)]
pub struct ContainerDependencies {
    pub elements: HashSet<usize>,
    pub layout_nodes: HashSet<usize>,
    pub invalidated: HashSet<usize>,
}
