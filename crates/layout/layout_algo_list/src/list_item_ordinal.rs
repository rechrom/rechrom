use std::cell::Cell;

use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::layout_object::{LayoutObjectClass, LayoutObjectFromNode};

use crate::layout_inline_list_item::LayoutInlineListItem;
use crate::layout_list_item::LayoutListItem;

// cpp: core/html/list_item_ordinal.h:112-119
#[derive(Default)]
pub struct ListItemOrdinal {
    value: Cell<i32>,
    needs_update: Cell<bool>,
}

impl ListItemOrdinal {
    // cpp: layoutng_list/list_item_ordinal_core.cc:9-9
    pub fn new() -> Self {
        Self {
            needs_update: Cell::new(true),
            ..Self::default()
        }
    }

    // Source: core/html/list_item_ordinal.cc:211-280. Rechrom's matching
    // RuntimeEnabledFeatures branch has CSSListCounterAccounting disabled, so
    // counter-set/reset accounting is intentionally excluded here just as it
    // is by Chromium in that configuration.
    //
    // `node` is the list item's GetNode(). Outside a Layout door's Document
    // lease it is None; the last computed value is returned then.
    pub fn Value(&self, node: Option<LiveNode<'_>>) -> i32 {
        if !self.needs_update.get() {
            return self.value.get();
        }
        let Some(node) = node else {
            return self.value.get();
        };
        let value = CalculateValue(node);
        self.value.set(value);
        self.needs_update.set(false);
        value
    }

    // cpp: layoutng_list/list_item_ordinal.h:62-63
    // The body (layoutng_list/list_item_ordinal.cc) is not translated yet. It
    // belongs to this package, so the untranslated abort lives here instead of
    // a link-time stub in base (it was `untranslated_symbols.rs`).
    pub fn ItemInsertedOrRemoved(
        _item: *const layout_base::internal::layout_object::LayoutObject,
    ) {
        eprintln!("untranslated LayoutNG symbol called: ListItemOrdinalItemInsertedOrRemoved");
        std::process::abort()
    }
}

// list_item_ordinal.cc IsListOwner: counters must not cross an <ol>, <ul> or
// <menu> list owner with a layout object, nor an element with style
// containment.
fn IsListOwner(node: LiveNode<'_>) -> bool {
    let object = LayoutObjectFromNode(node);
    if (node.IsHTMLElement("ol") || node.IsHTMLElement("ul") || node.IsHTMLElement("menu"))
        && !object.is_null()
    {
        return true;
    }
    !object.is_null() && unsafe { &*object }.ShouldApplyStyleContainment()
}

// list_item_ordinal.cc EnclosingList: the nearest list owner ancestor
// (LayoutTreeBuilderTraversal::Parent), else the first ancestor.
fn EnclosingList<'a>(item: LiveNode<'a>) -> Option<LiveNode<'a>> {
    let mut first = None;
    let mut parent = item.LayoutTreeBuilderTraversalParent();
    while let Some(node) = parent {
        if first.is_none() {
            first = Some(node);
        }
        if IsListOwner(node) {
            return Some(node);
        }
        parent = node.LayoutTreeBuilderTraversalParent();
    }
    first
}

// LayoutTreeBuilderTraversal::Previous(node, stay_within).
fn Previous<'a>(node: LiveNode<'a>, stay_within: Option<LiveNode<'a>>) -> Option<LiveNode<'a>> {
    if Some(node) == stay_within {
        return None;
    }
    if let Some(mut previous) = node.LayoutTreeBuilderPreviousSibling() {
        while let Some(last) = previous.LayoutTreeBuilderLastChild() {
            previous = last;
        }
        return Some(previous);
    }
    node.LayoutTreeBuilderTraversalParent()
}

// LayoutTreeBuilderTraversal::Next / NextSkippingChildren(node, stay_within).
fn Next<'a>(
    node: LiveNode<'a>,
    stay_within: LiveNode<'a>,
    skip_children: bool,
) -> Option<LiveNode<'a>> {
    if !skip_children {
        if let Some(child) = node.LayoutTreeBuilderFirstChild() {
            return Some(child);
        }
    }
    let mut current = node;
    while current != stay_within {
        if let Some(sibling) = current.LayoutTreeBuilderNextSibling() {
            return Some(sibling);
        }
        current = current.LayoutTreeBuilderTraversalParent()?;
    }
    None
}

// ListItemOrdinal::Get: the ordinal of a LayoutListItem or
// LayoutInlineListItem attached to `node`.
fn Ordinal(node: LiveNode<'_>) -> *mut ListItemOrdinal {
    let object = LayoutObjectFromNode(node);
    if object.is_null() {
        return std::ptr::null_mut();
    }
    match unsafe { &*object }.RuntimeClass() {
        LayoutObjectClass::ListItem => unsafe { &mut *object.cast::<LayoutListItem>() }.Ordinal(),
        LayoutObjectClass::InlineListItem => {
            unsafe { &mut *object.cast::<LayoutInlineListItem>() }.Ordinal()
        }
        _ => std::ptr::null_mut(),
    }
}

// list_item_ordinal.cc PreviousListItem.
fn PreviousListItem<'a>(
    list: Option<LiveNode<'a>>,
    item: LiveNode<'a>,
) -> Option<(LiveNode<'a>, *mut ListItemOrdinal)> {
    let mut current = Previous(item, list);
    while let Some(node) = current {
        if Some(node) == list {
            break;
        }
        let ordinal = Ordinal(node);
        if !ordinal.is_null() {
            let other_list = EnclosingList(node);
            if other_list == list {
                return Some((node, ordinal));
            }
            // We found ourself inside another list; skip the rest of it.
            // Chromium steps to Next(other_list) so that the loop's
            // Previous() lands on other_list itself, which may be a list
            // item: examine it next.
            if let Some(other_list) = other_list {
                current = Some(other_list);
                continue;
            }
        }
        current = Previous(node, list);
    }
    None
}

// list_item_ordinal.cc ItemCountForOrderedList.
fn ListItemCount(list: LiveNode<'_>) -> i32 {
    let mut count = 0i64;
    let mut current = Next(list, list, false);
    while let Some(node) = current {
        if IsListOwner(node) {
            current = Next(node, list, true);
            continue;
        }
        if !Ordinal(node).is_null() && EnclosingList(node) == Some(list) {
            count += 1;
        }
        current = Next(node, list, false);
    }
    count.min(i64::from(i32::MAX)) as i32
}

// list_item_ordinal.cc CalculateValue, reading HTMLLIElement's explicit
// value and HTMLOListElement's reversed / start from the live elements.
fn CalculateValue(node: LiveNode<'_>) -> i32 {
    if let Some(explicit) = node.ExplicitListItemValue() {
        return explicit;
    }
    let list = EnclosingList(node);
    let reversed = list.is_some_and(|list| list.IsReversed());
    let step = if reversed { -1i64 } else { 1i64 };
    let base = if let Some((previous_node, previous_ordinal)) = PreviousListItem(list, node) {
        i64::from(unsafe { &*previous_ordinal }.Value(Some(previous_node)))
    } else if let Some(list) = list {
        if let Some(start) = list.OrderedListStart() {
            i64::from(start) - step
        } else if reversed {
            i64::from(ListItemCount(list)) - step
        } else {
            0
        }
    } else {
        0
    };
    (base + step).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
