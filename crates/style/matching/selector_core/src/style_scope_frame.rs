// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// cpp: third_party/blink/renderer/core/css/style_scope_frame.h:34-124
// cpp: third_party/blink/renderer/core/css/rule_set.cc:1068-1075
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//
// The @scope records SelectorChecker reads (StyleScope), the per-element
// activation cache (StyleScopeFrame) and its values (StyleScopeActivation[s]).
// Elements and scope roots are the live dom arena indices. Frame caches live
// only for one match request, so DOM mutation cannot leave stale activations.
#![allow(non_snake_case)]

use crate::css_selector_list::{CSSSelectorList, CSSSelectorListRef};
use crate::match_flags::MatchFlags;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The compiled `@scope (<from>) to (<to>)` boundaries and parent chain of a
/// rule, as SelectorChecker reads Blink's StyleScope.
pub struct StyleScope {
    pub from: Option<CSSSelectorListRef>,
    pub to: Option<CSSSelectorListRef>,
    pub parent: Option<Rc<StyleScope>>,
    // cpp: style_scope_data.h:20-45. A shared StyleSheetContents can back
    // multiple CSSStyleSheets, so one parser-owned StyleScope may be
    // triggered by more than one stylesheet owner parent.
    pub implicit_roots: Vec<usize>,
}
impl StyleScope {
    pub fn Parent(&self) -> Option<&Rc<StyleScope>> {
        self.parent.as_ref()
    }
    pub fn From(&self) -> Option<&CSSSelectorListRef> {
        self.from.as_ref()
    }
    pub fn To(&self) -> Option<&CSSSelectorListRef> {
        self.to.as_ref()
    }
    // cpp: StyleScopeData::TriggersScope (style_scope_data.h:20-45).
    pub fn ElementTriggersScope(&self, element: usize) -> bool {
        self.implicit_roots.contains(&element)
    }
}
impl crate::selector_filter::SelectorFilterScope for StyleScope {
    fn From(&self) -> Option<&CSSSelectorList> {
        self.from.as_deref()
    }
    fn Parent(&self) -> Option<&Self> {
        self.parent.as_deref()
    }
}

// cpp: style_scope_frame.h:32-48 StyleScopeActivation.
pub struct StyleScopeActivation {
    pub root: Option<usize>,
    pub proximity: u32,
}

// cpp: style_scope_frame.h:50-68 StyleScopeActivations.
pub struct StyleScopeActivations {
    pub vector: Vec<StyleScopeActivation>,
    pub match_flags: MatchFlags,
}

// cpp: style_scope_frame.h:82-119 StyleScopeFrame.
pub struct StyleScopeFrame {
    element: usize,
    parent: Option<Rc<StyleScopeFrame>>,
    data: RefCell<HashMap<*const StyleScope, Rc<StyleScopeActivations>>>,
}
impl StyleScopeFrame {
    pub fn new(element: usize, parent: Option<Rc<Self>>) -> Rc<Self> {
        Rc::new(Self {
            element,
            parent,
            data: RefCell::new(HashMap::new()),
        })
    }

    pub fn Element(&self) -> usize {
        self.element
    }

    // cpp: style_scope_frame.cc:20-26 GetParentFrameOrNull.
    pub fn GetParentFrameOrNull(&self, parent_element: usize) -> Option<Rc<StyleScopeFrame>> {
        self.parent
            .as_ref()
            .filter(|parent| parent.element == parent_element)
            .cloned()
    }

    // cpp: style_scope_frame.h:116-117 data_ lookup in SelectorChecker::EnsureActivations
    // (selector_checker.cc:3897-3939).
    pub(crate) fn CachedActivations(&self, scope: &StyleScope) -> Option<Rc<StyleScopeActivations>> {
        self.data.borrow().get(&(scope as *const StyleScope)).cloned()
    }

    pub(crate) fn SetCachedActivations(
        &self,
        scope: &StyleScope,
        activations: Rc<StyleScopeActivations>,
    ) {
        self.data
            .borrow_mut()
            .insert(scope as *const StyleScope, activations);
    }
}
