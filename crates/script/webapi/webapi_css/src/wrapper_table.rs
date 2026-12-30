//! The CSSOM wrappers of the generated CSS interfaces: the wrapper id of
//! each native CSSOM object the realm has exposed.
//!
//! Blink's generated v8_css_*.cc callbacks unwrap a receiver to its
//! ScriptWrappable (InlineCSSStyleDeclaration, CSSComputedStyleDeclaration,
//! CSSStyleSheet, CSSRuleList, CSSRule, FontFaceSet) and ToV8 keeps one
//! wrapper per object in the main world (DOMDataStore). Here a wrapper id
//! names the object by the key the area resolves it with (`CSSReceiver`),
//! and the table hands out the same id for the same object, so
//! `sheet.cssRules === sheet.cssRules` ([SameObject]). The ids come from the
//! facade's collection / native-object id space.

use crate::bindings::{CSSReceiver, CSSWrappers};
use crate::style_sheet::{RulePath, StyleSheetRef};
use dom::font_loading::{FontFace as DOMFontFace, FONT_LOADING_API};
use crate::font_face_set::FontFaceSetDocument;
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use style::cssom_rules::CSSOMRuleKind;

/// The native object a CSS wrapper id names. Elements are named by their
/// wrapper id and resolved to an arena index on each call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CSSWrapperKey {
    InlineStyle(u64),
    /// getComputedStyle(element, pseudoElt): the element wrapper id and the
    /// parsed pseudo-element specifier (CSSComputedStyleDeclaration's
    /// element_ and pseudo_element_specifier_).
    ComputedStyle(u64, crate::computed_style::ComputedStylePseudo),
    StyleSheet(StyleSheetRef),
    /// The CSSRuleList of the sheet (root path) or of the rule at the path.
    RuleList(StyleSheetRef, RulePath),
    /// The CSSRule at the path, of the rule class its wrapper was created
    /// for.
    Rule(StyleSheetRef, RulePath, CSSOMRuleKind),
    /// The MediaList of the rule at the path.
    MediaList(StyleSheetRef, RulePath),
    /// The CSSStyleDeclaration of the rule at the path.
    RuleStyle(StyleSheetRef, RulePath),
    /// `document.fonts` of the Document wrapper id.
    FontFaceSet(u64),
    /// `styleSheets` of the Document or ShadowRoot wrapper id ([SameObject]
    /// StyleSheetList, TreeScope::StyleSheets).
    StyleSheetList(u64),
    /// A FontFace (`new FontFace(...)` or a face of document.fonts) by its
    /// DOM owner's identity (`dom::font_loading::FontFace::Owner`).
    FontFace(u64),
}

#[derive(Default)]
pub struct CSSWrapperTable {
    keys: foundation::IdMap<u64, CSSWrapperKey>,
    ids: HashMap<CSSWrapperKey, u64>,
    /// The declaration wrappers whose interceptor object exists (the
    /// runtime keeps it as the id's wrapper once created).
    interceptors: HashSet<u64>,
    fonts: [FontWrappers; FONT_LOADING_API as usize],
}

#[derive(Default)]
struct FontWrappers {
    sets: foundation::IdMap<u64, Rc<FontFaceSetDocument>>,
    /// The FontFace of each FontFace wrapper (the ScriptWrappable its V8
    /// wrapper keeps alive), by DOM owner identity.
    font_faces: foundation::IdMap<u64, Rc<DOMFontFace>>,
    /// Each FontFace's `loaded` promise (FontFace::loaded_property_'s
    /// promise in the main world), by DOM owner identity. Shared with the
    /// continuations that create it.
    loaded_promises: Rc<RefCell<HashMap<u64, HostValue>>>,
}

impl CSSWrapperTable {
    /// Record that declaration wrapper `id`'s interceptor object is being
    /// created: false when it already was.
    pub fn MarkInterceptorCreated(&mut self, id: u64) -> bool {
        self.interceptors.insert(id)
    }

    pub fn Key(&self, id: u64) -> Option<CSSWrapperKey> {
        self.keys.get(&id).copied()
    }

    /// The wrapper id bound to `key`, if any.
    pub fn Id(&self, key: CSSWrapperKey) -> Option<u64> {
        self.ids.get(&key).copied()
    }

    /// The area receiver of CSS wrapper `id`: `None` when `id` is no CSS
    /// wrapper, `Some(None)` when its element is gone. `node` resolves an
    /// element or Document wrapper id to its arena index.
    pub fn Receiver(
        &self,
        id: u64,
        node: &dyn Fn(u64) -> Option<usize>,
    ) -> Option<Option<CSSReceiver>> {
        Some(match self.Key(id)? {
            CSSWrapperKey::InlineStyle(element_id) => {
                node(element_id).map(|element| CSSReceiver::InlineStyle {
                    element,
                    element_id,
                })
            }
            CSSWrapperKey::ComputedStyle(element_id, pseudo) => node(element_id)
                .map(|element| CSSReceiver::ComputedStyle { element, pseudo }),
            CSSWrapperKey::StyleSheet(sheet) => Some(CSSReceiver::StyleSheet(sheet)),
            CSSWrapperKey::RuleList(sheet, parent) => Some(CSSReceiver::RuleList(sheet, parent)),
            CSSWrapperKey::Rule(sheet, path, kind) => Some(CSSReceiver::Rule { sheet, path, kind }),
            CSSWrapperKey::MediaList(sheet, rule) => Some(CSSReceiver::MediaList(sheet, rule)),
            CSSWrapperKey::RuleStyle(sheet, rule) => Some(CSSReceiver::RuleStyle(sheet, rule)),
            CSSWrapperKey::FontFaceSet(document) => {
                node(document).map(|document| CSSReceiver::FontFaceSet { document })
            }
            CSSWrapperKey::StyleSheetList(scope) => {
                node(scope).map(|scope| CSSReceiver::StyleSheetList { scope })
            }
            CSSWrapperKey::FontFace(owner) => self
                .fonts.first()
                .is_some_and(|fonts| fonts.font_faces.contains_key(&owner))
                .then_some(CSSReceiver::FontFace { owner }),
        })
    }

    /// The FontFace of FontFace wrapper key `owner`.
    pub fn FontFace(&self, owner: u64) -> Option<Rc<DOMFontFace>> {
        self.fonts.first()?.font_faces.get(&owner).cloned()
    }

    pub fn HasFontFaceSets(&self) -> bool {
        self.fonts.first().is_some_and(|fonts| !fonts.sets.is_empty())
    }

    pub(crate) fn ExistingFontFaceSet(&self, id: u64) -> Option<Rc<FontFaceSetDocument>> {
        self.fonts.first()?.sets.get(&id).cloned()
    }

    pub(crate) fn FontFaceSetDocument(&mut self, id: u64) -> Rc<FontFaceSetDocument> {
        self.fonts.first_mut().expect("FontLoading installed").sets.entry(id).or_default().clone()
    }

    /// The shared cell of the FontFaces' `loaded` promises.
    pub fn LoadedPromises(&self) -> Rc<RefCell<HashMap<u64, HostValue>>> {
        self.fonts.first().expect("FontLoading installed").loaded_promises.clone()
    }

    /// Bind wrapper `id` to `key` (FontFaceSet binds its EventTarget).
    pub fn Bind(&mut self, key: CSSWrapperKey, id: u64) {
        self.keys.insert(id, key);
        self.ids.insert(key, id);
    }

    /// The interface whose prototype the wrapper takes (FontFaceSet's
    /// native object is a generic EventTarget bound to the key before its
    /// wrapper exists).
    pub fn InterfaceName(&self, id: u64) -> Option<&'static str> {
        Some(match self.Key(id)? {
            CSSWrapperKey::InlineStyle(_)
            | CSSWrapperKey::ComputedStyle(..)
            | CSSWrapperKey::RuleStyle(..) => "CSSStyleDeclaration",
            CSSWrapperKey::StyleSheet(_) => "CSSStyleSheet",
            CSSWrapperKey::RuleList(..) => "CSSRuleList",
            // StyleRuleBase::CreateCSSOMWrapper: the rule class's interface.
            CSSWrapperKey::Rule(_, _, kind) => kind.InterfaceName(),
            CSSWrapperKey::MediaList(..) => "MediaList",
            CSSWrapperKey::FontFaceSet(_) => "FontFaceSet",
            CSSWrapperKey::StyleSheetList(_) => "StyleSheetList",
            CSSWrapperKey::FontFace(_) => "FontFace",
        })
    }

    /// Every CSS wrapper but CSSRuleList, MediaList and StyleSheetList
    /// (whose indexed getters need the host property path) resolves its
    /// members on its prototype.
    pub fn UsesOrdinaryProperties(&self, id: u64) -> bool {
        self.Key(id).is_some_and(|key| {
            !matches!(
                key,
                CSSWrapperKey::RuleList(..)
                    | CSSWrapperKey::MediaList(..)
                    | CSSWrapperKey::StyleSheetList(_)
            )
        })
    }

    /// Rebind every wrapper key of `sheet` whose rule path `map` changes:
    /// `Some(path)` moves the key, `None` unbinds it (the wrapper then names
    /// no rule of the sheet).
    fn RemapRulePaths(&mut self, sheet: StyleSheetRef, map: impl Fn(RulePath) -> Option<Option<RulePath>>) {
        let changes: Vec<(CSSWrapperKey, u64, Option<CSSWrapperKey>)> = self
            .ids
            .iter()
            .filter_map(|(key, id)| {
                let (key_sheet, path) = key.RulePath()?;
                if key_sheet != sheet {
                    return None;
                }
                let moved = map(path)?;
                Some((*key, *id, moved.map(|path| key.WithRulePath(path))))
            })
            .collect();
        for (old, id, new) in &changes {
            self.ids.remove(old);
            self.keys.remove(id);
            if new.is_none() {
                self.interceptors.remove(id);
            }
        }
        for (_, id, new) in changes {
            if let Some(new) = new {
                self.keys.insert(id, new);
                self.ids.insert(new, id);
            }
        }
    }

    /// CSSStyleSheet::insertRule / CSSGroupingRule::insertRule /
    /// deleteRule's child_rule_cssom_wrappers_ update: the wrappers of the
    /// rules after `index` in the list at `parent` (and everything below
    /// them) move with their rules; a deleted rule's wrappers leave.
    #[cfg(cssom_editing)]
    pub fn RulesMoved(&mut self, sheet: StyleSheetRef, parent: RulePath, index: usize, inserted: bool) {
        let depth = parent.Len();
        self.RemapRulePaths(sheet, |path| {
            if !path.IsBelow(&parent) {
                return None;
            }
            let at = path.Indices()[depth] as usize;
            if inserted {
                (at >= index).then(|| Some(path.WithIndexAt(depth, at as u32 + 1)))
            } else if at == index {
                Some(None)
            } else {
                (at > index).then(|| Some(path.WithIndexAt(depth, at as u32 - 1)))
            }
        });
    }

    /// CSSStyleSheet::SetText: every rule wrapper of the sheet leaves it.
    pub fn RulesReplaced(&mut self, sheet: StyleSheetRef) {
        self.RemapRulePaths(sheet, |path| (!path.IsRoot()).then_some(None));
    }
}

impl CSSWrapperKey {
    /// The sheet and rule path a rule-bearing key names.
    fn RulePath(&self) -> Option<(StyleSheetRef, RulePath)> {
        match *self {
            Self::RuleList(sheet, path)
            | Self::Rule(sheet, path, _)
            | Self::MediaList(sheet, path)
            | Self::RuleStyle(sheet, path) => Some((sheet, path)),
            _ => None,
        }
    }

    fn WithRulePath(&self, path: RulePath) -> Self {
        match *self {
            Self::RuleList(sheet, _) => Self::RuleList(sheet, path),
            Self::Rule(sheet, _, kind) => Self::Rule(sheet, path, kind),
            Self::MediaList(sheet, _) => Self::MediaList(sheet, path),
            Self::RuleStyle(sheet, _) => Self::RuleStyle(sheet, path),
            key => key,
        }
    }
}

/// The wrapper-id side of `CSSWrappers`: the table plus the facade's id
/// allocator (the collection / native-object id space).
pub struct CSSWrapperIds<'a> {
    pub table: &'a RefCell<CSSWrapperTable>,
    pub next: &'a Cell<u64>,
}

impl CSSWrapperIds<'_> {
    pub fn Id(&self, key: CSSWrapperKey) -> u64 {
        if let Some(id) = self.table.borrow().ids.get(&key) {
            return *id;
        }
        let id = self.next.get();
        self.next.set(id + 1);
        self.table.borrow_mut().Bind(key, id);
        id
    }
}

impl CSSWrappers for CSSWrapperIds<'_> {
    fn FontFace(&self, face: &Rc<DOMFontFace>) -> HostObjectRef {
        let owner = face.Owner().0;
        self.table
            .borrow_mut()
            .fonts.first_mut().expect("FontLoading installed")
            .font_faces
            .entry(owner)
            .or_insert_with(|| face.clone());
        HostObjectRef {
            id: self.Id(CSSWrapperKey::FontFace(owner)),
        }
    }
    fn FontFaceOf(&self, wrapper: u64) -> Option<Rc<DOMFontFace>> {
        let table = self.table.borrow();
        match table.Key(wrapper)? {
            CSSWrapperKey::FontFace(owner) => table.FontFace(owner),
            _ => None,
        }
    }
    fn FontFaceByOwner(&self, owner: u64) -> Option<Rc<DOMFontFace>> {
        self.table.borrow().FontFace(owner)
    }
    fn FontFaceSet(&self, document: u64) -> Option<HostObjectRef> {
        self.table
            .borrow()
            .Id(CSSWrapperKey::FontFaceSet(document))
            .map(|id| HostObjectRef { id })
    }
    fn StyleSheet(&self, sheet: StyleSheetRef) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::StyleSheet(sheet)),
        }
    }
    fn RuleList(&self, sheet: StyleSheetRef, parent: RulePath) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::RuleList(sheet, parent)),
        }
    }
    fn Rule(&self, sheet: StyleSheetRef, path: RulePath, kind: CSSOMRuleKind) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::Rule(sheet, path, kind)),
        }
    }
    fn MediaList(&self, sheet: StyleSheetRef, rule: RulePath) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::MediaList(sheet, rule)),
        }
    }
    #[cfg(cssom_editing)]
    fn RulesMoved(&self, sheet: StyleSheetRef, parent: RulePath, index: usize, inserted: bool) {
        self.table.borrow_mut().RulesMoved(sheet, parent, index, inserted);
    }
    fn RulesReplaced(&self, sheet: StyleSheetRef) {
        self.table.borrow_mut().RulesReplaced(sheet);
    }
}

