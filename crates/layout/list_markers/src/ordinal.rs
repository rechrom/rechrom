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

    // core/css/counters_attachment_context.cc:123-129,300-338. Share
    // the attached list owner and item count with ordinal calculation.
    // CSSListCounterAccounting is disabled in this configuration.
    pub(super) fn ListItemCounter(
        node: LiveNode<'_>,
    ) -> Option<layout_style::style::counter_directives::CounterDirectives> {
        let mut directive = layout_style::style::counter_directives::CounterDirectives::default();
        if node.IsHTMLElement("li") && !Ordinal(node).is_null() {
            if let Some(value) = node.ExplicitListItemValue() {
                directive.SetResetValue(i64::from(value));
            } else {
                let reversed = EnclosingList(node).is_some_and(|owner| owner.IsReversed());
                directive.AddIncrementValue(if reversed { -1 } else { 1 });
            }
        } else if node.IsHTMLElement("ol") {
            let reversed = node.IsReversed();
            let initial = node.OrderedListStart()
                .unwrap_or_else(|| if reversed { ListItemCount(node) } else { 1 });
            directive.SetResetValue(i64::from(initial.saturating_add(if reversed { 1 } else { -1 })));
        } else if node.IsHTMLElement("ul") || node.IsHTMLElement("menu") || node.IsHTMLElement("dir") {
            directive.SetResetValue(0);
        } else {
            return None;
        }
        Some(directive)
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
        // this tree are first queried during layout. A new owner cannot
        // have any cached values to invalidate.
        if !unsafe { LayoutObjectFromNode(list).as_ref() }
            .is_some_and(|owner| owner.EverHadLayout())
        {
            return;
        }

        // Structural changes follow ordinal order even with an explicit
        // start. A value attribute is handled separately in DOM order.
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
            if !Self::InvalidateSelf(sibling, ordinal) {
                break;
            }
            current = sibling;
        }
    }

    // core/html/html_li_element.cc:118-148, html_olist_element.cc:112-155,
    // list_item_ordinal.cc:294-303,323-357,427-436. Unlike insertion order,
    // explicit values always propagate in DOM order, even when reversed.
    pub fn UpdateFromElement(node: LiveNode<'_>) {
        let list = if node.IsHTMLElement("ol") {
            node
        } else {
            let ordinal = Ordinal(node);
            if ordinal.is_null() {
                return;
            }
            Self::InvalidateSelf(node, ordinal);
            let Some(list) = EnclosingList(node) else { return };
            list
        };
        // Explicit values are also read on first attachment. Later siblings
        // have no cached ordinals until the list has participated in layout.
        if !unsafe { LayoutObjectFromNode(list).as_ref() }
            .is_some_and(|owner| owner.EverHadLayout())
        {
            return;
        }
        let mut current = node;
        while let Some((sibling, ordinal)) = NextListItem(list, current) {
            Self::InvalidateSelf(sibling, ordinal);
            current = sibling;
        }
    }

    // core/html/list_item_ordinal.cc:281-292.
    fn InvalidateSelf(node: LiveNode<'_>, ordinal: *const Self) -> bool {
        if unsafe { &*ordinal }.needs_update.replace(true) {
            return false;
        }
        let object = LayoutObjectFromNode(node);
        // Ordinal was obtained from this attached item. No callback can
        // change its layout object between the lookup and notification.
        match unsafe { &*object }.RuntimeClass() {
            LayoutObjectClass::ListItem => {
                unsafe { &mut *object.cast::<LayoutListItem>() }.OrdinalValueChanged();
            }
            LayoutObjectClass::InlineListItem => {
                unsafe { &mut *object.cast::<LayoutInlineListItem>() }.OrdinalValueChanged();
            }
            _ => unreachable!("ordinal without a list item"),
        }
        true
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

// core/layout/list/list_marker.cc:179-195. Both block and inline list
// items own their ordinal. A marker queries it only after attachment.
pub(super) fn ValueForMarker(item: LiveNode<'_>) -> i32 {
    let ordinal = unsafe { Ordinal(item).as_ref() }.expect("attached list item");
    ordinal.Value(Some(item))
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
