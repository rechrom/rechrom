// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Source: chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
// core/css/counters_attachment_context.cc:22-111,123-129,207-401,482-664,
// core/css/style_engine.cc:865-950.
//! The attachment context borrows one fully reconciled document. A partial
//! reattachment can change counters in untouched following siblings.
use crate::internal::{
    layout_object::{LayoutObject, LayoutObjectFromNode},
    layout_object_factory_set::IListLayoutEngine,
};
use crate::layout_counter::LayoutCounter;
use dom_node::LiveNode;
use foundation::{AtomicString, DynamicTo};
use layout_style::style::{
    computed_style::ComputedStyle, computed_style_constants::PseudoId,
    counter_directives::CounterDirectives,
};
use std::collections::HashMap;
use style_values::EDisplay;

struct CounterEntry<'a> {
    element: LiveNode<'a>,
    value: i32,
}

// None marks a style containment boundary. Reads can cross one, writes cannot.
type CounterStack<'a> = Vec<Option<CounterEntry<'a>>>;

pub(super) struct CountersAttachmentContext<'a> {
    stacks: HashMap<AtomicString, CounterStack<'a>>,
    list_item: AtomicString,
    lists: Option<&'a dyn IListLayoutEngine>,
}

// LayoutTreeBuilderTraversal::LayoutParentElement skips display:contents,
// while IsAncestorOf walks through those elements and generated pseudos.
fn LayoutParent(mut element: LiveNode<'_>) -> Option<LiveNode<'_>> {
    while let Some(parent) = element.LayoutTreeBuilderTraversalParent() {
        if !parent.IsElementNode() {
            return None;
        }
        if !parent
            .GetComputedStyle()
            .is_some_and(|s| s.Display() == EDisplay::kContents)
        {
            return Some(parent);
        }
        element = parent;
    }
    None
}

fn IsAncestorOf(ancestor: LiveNode<'_>, mut element: LiveNode<'_>) -> bool {
    while let Some(parent) = element.LayoutTreeBuilderTraversalParent() {
        if parent == ancestor {
            return true;
        }
        element = parent;
    }
    false
}

fn AllowsCounters(style: &ComputedStyle) -> bool {
    matches!(
        style.StyleType(),
        PseudoId::kPseudoIdNone
            | PseudoId::kPseudoIdCheckMark
            | PseudoId::kPseudoIdBefore
            | PseudoId::kPseudoIdAfter
            | PseudoId::kPseudoIdExpandIcon
            | PseudoId::kPseudoIdPickerIcon
            | PseudoId::kPseudoIdInterestButton
            | PseudoId::kPseudoIdMarker
            | PseudoId::kPseudoIdScrollMarkerGroup
            | PseudoId::kPseudoIdScrollMarker
    )
}

impl<'a> CountersAttachmentContext<'a> {
    pub(super) fn new(lists: Option<&'a dyn IListLayoutEngine>) -> Self {
        Self {
            stacks: HashMap::new(),
            list_item: AtomicString::from_str("list-item"),
            lists,
        }
    }

    // StyleEngine::UpdateCounters. One attachment context belongs to one
    // document walk. Consume it so no borrowed node can enter a later walk.
    pub(super) fn Update(mut self, root: LiveNode<'a>) -> bool {
        let mut changed = false;
        let mut pending = vec![(root, None)];
        while let Some((element, leaving)) = pending.pop() {
            let object = LayoutObjectFromNode(element);
            if let Some(implicit) = leaving {
                self.LeaveObject(element, unsafe { &*object }.StyleRef(), implicit);
                continue;
            }
            if element != root {
                if let Some(sibling) = element.LayoutTreeBuilderNextSibling() {
                    pending.push((sibling, None));
                }
            }
            if !element.IsElementNode() {
                continue;
            }
            if let Some(owner) = unsafe { object.as_ref() } {
                let implicit = self.EnterObject(element, owner);
                pending.push((element, Some(implicit)));
            }
            if element.IsPseudoElement()
                && element
                    .GetComputedStyle()
                    .is_some_and(|s| s.GetContentData().is_some())
            {
                // Flattened pseudo-elements put their children directly
                // under the layout parent. Only visit this pseudo's content.
                let owner = if object.is_null() {
                    LayoutParent(element).map_or(std::ptr::null_mut(), LayoutObjectFromNode)
                } else {
                    object
                };
                if let Some(owner) = unsafe { owner.as_ref() } {
                    changed |= self.UpdateLayoutCounters(element, owner);
                }
            }
            if let Some(child) = element.LayoutTreeBuilderFirstChild() {
                pending.push((child, None));
            }
        }
        changed
    }

    // style_engine.cc:878-892. A marker's text can be several boxes deep.
    fn UpdateLayoutCounters(&mut self, element: LiveNode<'a>, owner: &LayoutObject) -> bool {
        let mut changed = false;
        let mut child = owner.NextInPreOrder(owner);
        while let Some(object) = unsafe { child.as_ref() } {
            let next = object.NextInPreOrder(owner);
            if object.HitTestNodeOwner() == Some(element.Id()) {
                if let Some(counter) = unsafe { DynamicTo::<LayoutCounter>(child).as_mut() } {
                    let values = self.GetCounterValues(
                        element,
                        counter.Identifier(),
                        counter.Separator().IsNull(),
                    );
                    changed |= counter.SetCounterText(values, |name, scope| {
                        let document = element.GetDocument();
                        let styles = document.StyleState().counter_styles.as_ref()?;
                        let root = document.StyleTreeScopeRoot(scope)?;
                        styles.FindCounterStyle(document.LiveNodeAt(root), name)
                    });
                }
            }
            child = next;
        }
        changed
    }

    // counters_attachment_context.cc:207-298. Apply the element's own
    // directives outside any containment boundary it establishes.
    fn EnterObject(&mut self, element: LiveNode<'a>, object: &LayoutObject) -> bool {
        let style = object.StyleRef();
        let directives = unsafe { style.GetCounterDirectivesMap().as_ref() };
        if (!object.IsText() || object.IsBR()) && AllowsCounters(style) {
            if let Some(map) = directives {
                for (name, directive) in map.iter() {
                    if directive.IsDefined() {
                        Self::ProcessCounter(
                            self.stacks.entry(name.clone()).or_default(),
                            element,
                            directive,
                        );
                    }
                }
            }
        }
        let mut implicit = false;
        if !directives.is_some_and(|map| map.contains_key(&self.list_item)) {
            if let Some(directive) = self.lists.and_then(|lists| lists.ListItemCounter(element)) {
                let stack = self.stacks.entry(self.list_item.clone()).or_default();
                Self::ProcessCounter(stack, element, &directive);
                implicit = true;
            }
        }
        if style.ContainsStyle() {
            for stack in self.stacks.values_mut() {
                stack.push(None);
            }
        }
        implicit
    }

    fn LeaveObject(&mut self, element: LiveNode<'a>, style: &ComputedStyle, implicit: bool) {
        if style.ContainsStyle() {
            for stack in self.stacks.values_mut() {
                while let Some(Some(_)) = stack.pop() {}
            }
        }
        if let Some(map) = unsafe { style.GetCounterDirectivesMap().as_ref() } {
            for (name, directive) in map.iter() {
                if directive.IsReset() {
                    self.RemoveCounterIfAncestorExists(element, name);
                }
            }
        }
        if implicit {
            let name = self.list_item.clone();
            self.RemoveCounterIfAncestorExists(element, &name);
        }
    }

    // counters_attachment_context.cc:341-401,482-553,604-634.
    fn ProcessCounter(
        stack: &mut CounterStack<'a>,
        element: LiveNode<'a>,
        directive: &CounterDirectives,
    ) {
        Self::RemoveStaleCounters(stack, element);
        if let Some(Some(current)) = stack.last_mut() {
            if !directive.IsReset() {
                current.value = directive.CalculateCounterValue(current.value);
                return;
            }
            // A reset on a later sibling replaces that sibling's instance.
            if LayoutParent(current.element) == LayoutParent(element) {
                stack.pop();
            }
        }
        stack.push(Some(CounterEntry {
            element,
            value: directive.CalculateCounterValue(0),
        }));
    }

    fn GetCounterValues(
        &mut self,
        element: LiveNode<'a>,
        name: &AtomicString,
        only_last: bool,
    ) -> Vec<i32> {
        let mut values = Vec::new();
        if let Some(stack) = self.stacks.get_mut(name) {
            Self::RemoveStaleCounters(stack, element);
            for entry in stack.iter().rev().flatten() {
                values.push(entry.value);
                if only_last {
                    break;
                }
            }
        }
        if values.is_empty() {
            values.push(0);
        }
        values
    }

    fn RemoveStaleCounters(stack: &mut CounterStack<'a>, element: LiveNode<'a>) {
        while let Some(Some(last)) = stack.last() {
            if LayoutParent(last.element).is_none_or(|parent| IsAncestorOf(parent, element)) {
                break;
            }
            stack.pop();
        }
    }

    // counters_attachment_context.cc:556-602. An ancestor's instance wins
    // again when leaving a nested reset. An ordinary sibling reset survives.
    fn RemoveCounterIfAncestorExists(&mut self, element: LiveNode<'a>, name: &AtomicString) {
        let Some(stack) = self.stacks.get_mut(name) else {
            return;
        };
        let [.., Some(previous), Some(current)] = stack.as_slice() else {
            return;
        };
        if current.element != element {
            return;
        }
        if IsAncestorOf(previous.element, element)
            || LayoutParent(previous.element).is_some_and(|parent| {
                Some(parent) != LayoutParent(element) && IsAncestorOf(parent, element)
            })
        {
            stack.pop();
        }
    }
}
