use std::cell::Cell;

use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass, LayoutObjectFromNode};

use crate::inline_item::LayoutInlineListItem;
use crate::item::LayoutListItem;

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

    // core/html/list_item_ordinal.cc:281-292,305-321,440-477.
    pub fn ItemInsertedOrRemoved(item: &LayoutObject) {
        // A document can be released without a live DOM lease. No other
        // ordinal in that document will be queried during destruction.
        let Some(node) = item.GetNode() else { return };
        let Some(list) = EnclosingList(node) else {
            return;
        };
        // Blink skips the scan while the list is being attached. Ordinals in
        // this tree are resolved lazily by post-layout queries. A new owner
        // cannot have any cached values to invalidate.
        if !unsafe { LayoutObjectFromNode(list).as_ref() }
            .is_some_and(|owner| owner.EverHadLayout())
        {
            return;
        }

        let reversed = list.IsReversed();
        let mut current = node;
        loop {
            let next = if reversed {
                PreviousListItem(Some(list), current)
            } else {
                NextListItem(list, current)
            };
            let Some((sibling, ordinal)) = next else {
                break;
            };
            // An already dirty ordinal marks the start of a dirty suffix.
            if unsafe { &*ordinal }.needs_update.replace(true) {
                break;
            }
            let object = LayoutObjectFromNode(sibling);
            // The ordinal was obtained from this live sibling. No callback
            // can change its object between the lookup and this notification.
            match unsafe { &*object }.RuntimeClass() {
                LayoutObjectClass::ListItem => {
                    unsafe { &mut *object.cast::<LayoutListItem>() }.OrdinalValueChanged();
                }
                LayoutObjectClass::InlineListItem => {
                    unsafe { &mut *object.cast::<LayoutInlineListItem>() }.OrdinalValueChanged();
                }
                _ => unreachable!("ordinal without a list item"),
            }
            current = sibling;
        }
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
fn Ordinal(node: LiveNode<'_>) -> *const ListItemOrdinal {
    let object = LayoutObjectFromNode(node);
    if object.is_null() {
        return std::ptr::null();
    }
    match unsafe { &*object }.RuntimeClass() {
        LayoutObjectClass::ListItem => unsafe { &*object.cast::<LayoutListItem>() }.Ordinal(),
        LayoutObjectClass::InlineListItem => {
            unsafe { &*object.cast::<LayoutInlineListItem>() }.Ordinal()
        }
        _ => std::ptr::null(),
    }
}

// core/html/list_item_ordinal.cc:117-145. A nested list owns a separate counter.
fn NextListItem<'a>(
    list: LiveNode<'a>,
    item: LiveNode<'a>,
) -> Option<(LiveNode<'a>, *const ListItemOrdinal)> {
    let mut current = Next(item, list, false);
    while let Some(node) = current {
        let nested = IsListOwner(node);
        if !nested {
            let ordinal = Ordinal(node);
            if !ordinal.is_null() {
                return Some((node, ordinal));
            }
        }
        current = Next(node, list, nested);
    }
    None
}

// list_item_ordinal.cc PreviousListItem.
fn PreviousListItem<'a>(
    list: Option<LiveNode<'a>>,
    item: LiveNode<'a>,
) -> Option<(LiveNode<'a>, *const ListItemOrdinal)> {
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

// dom_to_layout/layout_object_tree_builder.cc:806-851. The generated
// text child is needed during attachment, before the list is complete.
// Do not populate the resident ordinal cache from a partial sibling tree.
pub(super) fn ValueDuringAttachment(item: LiveNode<'_>) -> i32 {
    let Some(list) = item.parentNode().filter(|node| node.IsHTMLElement("ol")) else {
        return 1;
    };
    let document = list.GetDocument();
    let children = document.Node(list.Index()).Children();
    let items = children
        .iter()
        .map(|&index| document.LiveNodeAt(index))
        .filter(|node| node.IsHTMLElement("li"));
    let reversed = list.IsReversed();
    let mut value = list.OrderedListStart().unwrap_or_else(|| {
        if reversed {
            items.clone().count().min(i32::MAX as usize) as i32
        } else {
            1
        }
    });
    let step = if reversed { -1 } else { 1 };
    for node in items {
        if let Some(explicit) = node.ExplicitListItemValue() {
            value = explicit;
        }
        if node == item {
            break;
        }
        value = value.saturating_add(step);
    }
    value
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
