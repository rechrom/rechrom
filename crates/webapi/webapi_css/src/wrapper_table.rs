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
use crate::style_sheet::StyleSheetRef;
use javascript::javascript_runtime::HostObjectRef;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// The native object a CSS wrapper id names. Elements are named by their
/// wrapper id and resolved to an arena index on each call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CSSWrapperKey {
    InlineStyle(u64),
    ComputedStyle(u64),
    StyleSheet(StyleSheetRef),
    RuleList(StyleSheetRef),
    Rule(StyleSheetRef, usize),
    /// `document.fonts` of the Document wrapper id.
    FontFaceSet(u64),
    /// `styleSheets` of the Document or ShadowRoot wrapper id ([SameObject]
    /// StyleSheetList, TreeScope::StyleSheets).
    StyleSheetList(u64),
}

#[derive(Default)]
pub struct CSSWrapperTable {
    keys: HashMap<u64, CSSWrapperKey>,
    ids: HashMap<CSSWrapperKey, u64>,
    /// The declaration wrappers whose interceptor object exists (the
    /// runtime keeps it as the id's wrapper once created).
    interceptors: HashSet<u64>,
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
            CSSWrapperKey::ComputedStyle(element_id) => {
                node(element_id).map(|element| CSSReceiver::ComputedStyle {
                    element,
                    element_id,
                })
            }
            CSSWrapperKey::StyleSheet(sheet) => Some(CSSReceiver::StyleSheet(sheet)),
            CSSWrapperKey::RuleList(sheet) => Some(CSSReceiver::RuleList(sheet)),
            CSSWrapperKey::Rule(sheet, index) => Some(CSSReceiver::Rule(sheet, index)),
            CSSWrapperKey::FontFaceSet(document) => {
                node(document).map(|document| CSSReceiver::FontFaceSet { document })
            }
            CSSWrapperKey::StyleSheetList(scope) => {
                node(scope).map(|scope| CSSReceiver::StyleSheetList { scope })
            }
        })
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
            CSSWrapperKey::InlineStyle(_) | CSSWrapperKey::ComputedStyle(_) => {
                "CSSStyleDeclaration"
            }
            CSSWrapperKey::StyleSheet(_) => "CSSStyleSheet",
            CSSWrapperKey::RuleList(_) => "CSSRuleList",
            // The projected CSSOM exposes style rules only.
            CSSWrapperKey::Rule(..) => "CSSStyleRule",
            CSSWrapperKey::FontFaceSet(_) => "FontFaceSet",
            CSSWrapperKey::StyleSheetList(_) => "StyleSheetList",
        })
    }

    /// Every CSS wrapper but CSSRuleList and StyleSheetList (whose indexed
    /// getters need the host property path) resolves its members on its
    /// prototype.
    pub fn UsesOrdinaryProperties(&self, id: u64) -> bool {
        self.Key(id).is_some_and(|key| {
            !matches!(key, CSSWrapperKey::RuleList(_) | CSSWrapperKey::StyleSheetList(_))
        })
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
    fn StyleSheet(&self, sheet: StyleSheetRef) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::StyleSheet(sheet)),
        }
    }
    fn RuleList(&self, sheet: StyleSheetRef) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::RuleList(sheet)),
        }
    }
    fn Rule(&self, sheet: StyleSheetRef, index: usize) -> HostObjectRef {
        HostObjectRef {
            id: self.Id(CSSWrapperKey::Rule(sheet, index)),
        }
    }
}

