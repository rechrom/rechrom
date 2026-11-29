// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/accessibility/ax_object_cache.cc:
// 66-141 (ARIARoleWidgetSet, IncludesARIAWidgetRole,
// HasInteractiveARIAAttribute, AXObjectCache::
// IsInsideFocusableElementOrARIAWidget), reached through
// WebNode::IsInsideFocusableElementOrARIAWidget (web_node.cc:245-248) by
// GestureManager::ShowUnhandledTapUIIfNeeded (gesture_manager.cc:672-697).
//
// The static AXObjectCache query needs no accessibility tree: it reads the
// Document's elements, their focusability and their ARIA attributes.

use crate::core::dom::document_focus::DocumentFocus;

// Source: ax_object_cache.cc:70-85. A DeprecatedCaseFoldingHashTraits set.
const ARIA_ROLE_WIDGET_SET: &[&str] = &[
    // From http://www.w3.org/TR/wai-aria/roles#widget_roles
    "alert", "alertdialog", "button", "checkbox", "dialog", "gridcell", "link",
    "log", "marquee", "menuitem", "menuitemcheckbox", "menuitemradio", "option",
    "progressbar", "radio", "scrollbar", "slider", "spinbutton", "status",
    "tab", "tabpanel", "textbox", "timer", "tooltip", "treeitem",
    // Composite user interface widgets.
    "combobox", "grid", "listbox", "menu", "menubar", "radiogroup", "tablist",
    "tree", "treegrid",
];

// Source: ax_object_cache.cc:87-96.
fn IncludesARIAWidgetRole(role: &str) -> bool {
    role.split(' ')
        .filter(|child| !child.is_empty())
        .any(|child| {
            ARIA_ROLE_WIDGET_SET
                .iter()
                .any(|widget| widget.eq_ignore_ascii_case(child))
        })
}

// Source: ax_object_cache.cc:98-122.
const ARIA_INTERACTIVE_WIDGET_ATTRIBUTES: &[&str] = &[
    "aria-actions",
    "aria-activedescendant",
    "aria-checked",
    "aria-controls",
    // If it's disabled, it can be made interactive.
    "aria-disabled",
    "aria-haspopup",
    "aria-multiselectable",
    "aria-required",
    "aria-selected",
];

impl DocumentFocus {
    // Source: ax_object_cache.cc:126-141
    // (AXObjectCache::IsInsideFocusableElementOrARIAWidget). The loop's
    // HTMLBodyElement test reads the original node, as the source does.
    pub fn IsInsideFocusableElementOrARIAWidget(&self, node: u64) -> bool {
        self.WithFocusability(|document, focus| {
            let Some(start) = document.FindNodeById(node) else {
                return false;
            };
            let start_is_body = document.Node(start).IsHTMLElement("body");
            let mut current = Some(start);
            while let Some(index) = current {
                let element = document.Node(index);
                if element.Type() == dom::DOMNodeType::kElement {
                    if focus.IsFocusable(index) {
                        return true;
                    }
                    if element
                        .FindAttribute("role")
                        .is_some_and(|role| !role.value.is_empty() && IncludesARIAWidgetRole(&role.value))
                    {
                        return true;
                    }
                    // HasInteractiveARIAAttribute (ax_object_cache.cc:98-122).
                    if ARIA_INTERACTIVE_WIDGET_ATTRIBUTES
                        .iter()
                        .any(|name| element.FindAttribute(name).is_some())
                    {
                        return true;
                    }
                }
                current = element.Parent();
                if start_is_body {
                    break;
                }
            }
            false
        })
    }
}
