// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Typed element and pseudo requests shared by rule collection and cascade.
use crate::scrollbar_style::{ScrollbarStylePart, ScrollbarStyleState};
use foundation::{AtomicString, Persistent};
use layout_style::style::{computed_style::ComputedStyle, computed_style_constants::PseudoId};
use std::rc::Rc;

pub type ComputedStyleHandle = Persistent<ComputedStyle>;

// cpp: style_request.h:34-40 StyleRequest::SearchTextRequest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchTextRequest {
    kNone,
    kCurrent,
    kNotCurrent,
}

// cpp: style_request.h:30-120. The pseudo-element part of StyleRequest that
// ElementRuleCollector and SelectorChecker read.
#[derive(Clone, Debug)]
pub struct StyleRequest {
    pub id: PseudoId,
    pub originating_id: PseudoId,
    pub argument: Option<AtomicString>,
    pub ident_list: Vec<AtomicString>,
    pub search_text: SearchTextRequest,
    pub scrollbar: Option<Rc<ScrollbarStyleState>>,
    pub scrollbar_part: ScrollbarStylePart,
    // cpp: style_request.h:52 originating_element_style: the originating
    // element's style a pseudo-element's cascade inherits highlight and
    // originating-element values from.
    pub originating_style: Option<ComputedStyleHandle>,
    // cpp: style_request.h:50-51 parent_override / layout_parent_override: the
    // explicit inheritance and layout parents StyleResolver::ResolveBaseStyle
    // supplies instead of the flat-tree parent's style.
    pub parent_override: Option<ComputedStyleHandle>,
    pub layout_parent_override: Option<ComputedStyleHandle>,
}
// Equal requests ask for the same pseudo of the same originating style
// (compared by identity).
impl PartialEq for StyleRequest {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.originating_id == other.originating_id
            && self.argument == other.argument
            && self.ident_list == other.ident_list
            && self.search_text == other.search_text
            && self.scrollbar == other.scrollbar
            && self.scrollbar_part == other.scrollbar_part
            && self.originating_style.as_ref().map(|style| style.Get())
                == other.originating_style.as_ref().map(|style| style.Get())
    }
}
impl Eq for StyleRequest {}
impl Default for StyleRequest {
    fn default() -> Self {
        Self::Element()
    }
}
impl StyleRequest {
    pub fn Element() -> Self {
        Self {
            id: PseudoId::kPseudoIdNone,
            originating_id: PseudoId::kPseudoIdNone,
            argument: None,
            ident_list: Vec::new(),
            search_text: SearchTextRequest::kNone,
            scrollbar: None,
            scrollbar_part: ScrollbarStylePart::kNoPart,
            originating_style: None,
            parent_override: None,
            layout_parent_override: None,
        }
    }

    pub fn Pseudo(id: PseudoId, argument: Option<AtomicString>) -> Self {
        Self {
            id,
            originating_id: PseudoId::kPseudoIdNone,
            argument,
            ident_list: Vec::new(),
            search_text: SearchTextRequest::kNone,
            scrollbar: None,
            scrollbar_part: ScrollbarStylePart::kNoPart,
            originating_style: None,
            parent_override: None,
            layout_parent_override: None,
        }
    }

    pub fn NestedPseudo(originating_id: PseudoId, id: PseudoId) -> Self {
        Self {
            id,
            originating_id,
            argument: None,
            ident_list: Vec::new(),
            search_text: SearchTextRequest::kNone,
            scrollbar: None,
            scrollbar_part: ScrollbarStylePart::kNoPart,
            originating_style: None,
            parent_override: None,
            layout_parent_override: None,
        }
    }
}

// cpp: element_resolve_context.h:39-98. The element being styled (its rules are
// collected; a pseudo-element is styled through its originating element and
// `pseudo_id`), with the parent and root element styles the resolver state
// inherits from. A cascade over declarations alone (no DOM node) has no
// element.
#[derive(Clone, Debug)]
pub struct ElementResolveContext {
    pub element: Option<usize>,
    pub parent_style: Option<ComputedStyleHandle>,
    pub root_element_style: Option<ComputedStyleHandle>,
    pub pseudo_id: PseudoId,
}
impl ElementResolveContext {
    pub fn new(
        element: Option<usize>,
        parent_style: Option<ComputedStyleHandle>,
        root_element_style: Option<ComputedStyleHandle>,
        pseudo_id: PseudoId,
    ) -> Self {
        Self {
            element,
            parent_style,
            root_element_style,
            pseudo_id,
        }
    }
    /// The context rule collection runs over.
    pub fn ForElement(element: usize) -> Self {
        Self::new(Some(element), None, None, PseudoId::kPseudoIdNone)
    }
    /// cpp: ElementResolveContext::GetElement(). Rule collection always has
    /// an element.
    pub fn Element(&self) -> usize {
        self.element
            .expect("ElementResolveContext for rule collection has an element")
    }
}
