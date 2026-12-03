// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: core/editing/text_offset_mapping.cc:25-92,106-114,154-271,482-485.
//! Native half of TextOffsetMapping's inline-contents selection. DOM/flat-tree
//! forward traversal remains in Editing. Only the selected block's opaque
//! shared identity crosses the Layout package boundary.
use super::LayoutNode;
use crate::internal::{
    layout_block::LayoutBlock,
    layout_block_flow::LayoutBlockFlow,
    layout_object::{LayoutObject, LayoutObjectFromNode},
};
use dom_node::LiveNode;
use foundation::{DynamicTo, Persistent, RuntimeEnabledFeatures};

/// The actual retained LayoutBlockFlow identity, including anonymous blocks.
/// Equality is TextOffsetMapping::InlineContents::operator==; no DOM node ID,
/// LayoutObject pointer, geometry or tree projection is exposed to consumers.
#[derive(Clone)]
pub struct EditingInlineContentsBlockIdentity {
    owner: Persistent<LayoutBlockFlow>,
    before: Option<Persistent<LayoutObject>>,
    first: Option<Persistent<LayoutObject>>,
    last: Option<Persistent<LayoutObject>>,
    after: Option<Persistent<LayoutObject>>,
}
impl PartialEq for EditingInlineContentsBlockIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.owner.Get() == other.owner.Get()
    }
}
impl Eq for EditingInlineContentsBlockIdentity {}
impl EditingInlineContentsBlockIdentity {
    // Source: text_offset_mapping.cc:502-587. Source pointer state is kept on
    // this existing inline-contents owner; only native Position values leave.
    pub fn GetRange(&self) -> Option<(crate::EditingPosition, crate::EditingPosition)> {
        use crate::{EditingPosition as P, EditingPositionAnchorType as A};
        let Some(first) = self.first.as_ref() else {
            let node = unsafe { (&*self.owner.Get()).NonPseudoDOMNodeHandle() }?;
            return Some((
                P::new(node.Id(), 0),
                P::WithAnchor(node.Id(), 0, A::AfterChildren),
            ));
        };
        let first = unsafe { (&*first.Get()).NonPseudoDOMNode() }?;
        let last = unsafe { (&*self.last.as_ref()?.Get()).NonPseudoDOMNode() }?;
        let begin = if first.IsTextNode() {
            P::new(first.Id(), 0)
        } else {
            P::WithAnchor(first.Id(), 0, A::BeforeAnchor)
        };
        let end = if last.IsTextNode() {
            // Position::LastPositionInNode of a Text: its UTF-16 length.
            P::new(last.Id(), last.DataUTF16().len())
        } else {
            P::WithAnchor(last.Id(), 0, A::AfterAnchor)
        };
        Some((begin, end))
    }
    pub fn LastPositionBeforeBlockFlow(&self) -> crate::EditingPosition {
        use crate::{EditingPosition as P, EditingPositionAnchorType as A};
        if let Some(before) = &self.before {
            let mut block = unsafe { &*before.Get() }.SlowLastChild();
            while let Some(object) = unsafe { block.as_ref() } {
                if let Some(node) = object.NonPseudoDOMNodeHandle() {
                    return P::WithAnchor(node.Id(), 0, A::AfterChildren);
                }
                let mut last = None;
                let mut runner = object.SlowFirstChild();
                while let Some(current) = unsafe { runner.as_ref() } {
                    if let Some(node) = current.NonPseudoDOMNodeHandle() {
                        last = Some(node);
                    }
                    runner = NextForInlineContents(current, object);
                }
                if let Some(node) = last {
                    return P::WithAnchor(node.Id(), 0, A::AfterAnchor);
                }
                block = object.PreviousSibling();
            }
        }
        let node = unsafe { (&*self.owner.Get()).NonPseudoDOMNodeHandle() }.or_else(|| {
            self.first
                .as_ref()
                .and_then(|first| unsafe { (&*first.Get()).NonPseudoDOMNodeHandle() })
        });
        node.map_or_else(P::default, |node| {
            P::WithAnchor(node.Id(), 0, A::BeforeAnchor)
        })
    }
    pub fn FirstPositionAfterBlockFlow(&self) -> crate::EditingPosition {
        use crate::{EditingPosition as P, EditingPositionAnchorType as A};
        if let Some(after) = &self.after {
            let mut block = unsafe { &*after.Get() }.SlowFirstChild();
            while let Some(object) = unsafe { block.as_ref() } {
                if let Some(node) = object.NonPseudoDOMNodeHandle() {
                    return P::WithAnchor(node.Id(), 0, A::BeforeAnchor);
                }
                let mut runner = object.SlowFirstChild();
                while let Some(current) = unsafe { runner.as_ref() } {
                    if let Some(node) = current.NonPseudoDOMNodeHandle() {
                        return P::WithAnchor(node.Id(), 0, A::BeforeAnchor);
                    }
                    runner = NextForInlineContents(current, object);
                }
                block = object.NextSibling();
            }
        }
        let node = unsafe { (&*self.owner.Get()).NonPseudoDOMNodeHandle() }.or_else(|| {
            self.last
                .as_ref()
                .and_then(|last| unsafe { (&*last.Get()).NonPseudoDOMNodeHandle() })
        });
        node.map_or_else(P::default, |node| {
            P::WithAnchor(node.Id(), 0, A::AfterAnchor)
        })
    }
}
impl std::fmt::Debug for EditingInlineContentsBlockIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EditingInlineContentsBlockIdentity")
    }
}

fn HasNonPseudoNode(parent: &LayoutObject) -> bool {
    if parent.NonPseudoDOMNodeHandle().is_some() {
        return true;
    }
    let mut runner = parent as *const LayoutObject;
    while let Some(object) = unsafe { runner.as_ref() } {
        if object.NonPseudoDOMNodeHandle().is_some() {
            return true;
        }
        runner = object.NextInPreOrder(parent);
    }
    false
}
fn CanBeInlineContentsContainer(object: &LayoutObject) -> bool {
    let Some(block) = (unsafe { DynamicTo::<LayoutBlockFlow>(object).as_ref() }) else {
        return false;
    };
    if !block.ChildrenInline() || block.IsInline() || block.IsRuby() {
        return false;
    }
    block.NonPseudoDOMNodeHandle().is_some() || HasNonPseudoNode(block)
}
fn RootInlineContentsContainerOf(block: &LayoutBlockFlow) -> &LayoutBlockFlow {
    debug_assert!(block.ChildrenInline());
    let mut root = block;
    let mut runner = block.ContainingBlock();
    while let Some(containing) = unsafe { runner.as_ref() } {
        let Some(flow) = (unsafe { DynamicTo::<LayoutBlockFlow>(containing).as_ref() }) else {
            break;
        };
        if !containing.ChildrenInline() {
            break;
        }
        root = flow;
        runner = containing.ContainingBlock();
    }
    debug_assert!(!root.IsInline());
    root
}
fn ComputeInlineContentsAsBlockFlow(object: &LayoutObject) -> Option<&LayoutBlockFlow> {
    let mut block = DynamicTo::<LayoutBlock>(object);
    if block.is_null() {
        block = object.ContainingBlock();
    }
    debug_assert!(!block.is_null());
    let block = unsafe { block.as_ref() }?;
    let flow = unsafe { DynamicTo::<LayoutBlockFlow>(block).as_ref() }?;
    if !flow.ChildrenInline() {
        return None;
    }
    let flow = if flow.IsInline() {
        RootInlineContentsContainerOf(flow)
    } else {
        flow
    };
    CanBeInlineContentsContainer(flow).then_some(flow)
}
fn ShouldSkipChildren(node: LiveNode<'_>) -> bool {
    // IsTextControl(node) || node.GetShadowRoot()->IsUserAgent().
    let facts = node.EditingNodeFacts();
    facts.is_text_control || facts.has_user_agent_shadow_root
}
fn NextForInlineContents(object: &LayoutObject, container: &LayoutObject) -> *mut LayoutObject {
    if object.IsBlockInInline() || object.NonPseudoDOMNode().is_some_and(ShouldSkipChildren) {
        object.NextInPreOrderAfterChildren(container)
    } else {
        object.NextInPreOrder(container)
    }
}
/// Node::IsDescendantOf (node.cc): same TreeScope, then the parent chain.
fn NodeIsDescendantOf(node: LiveNode<'_>, ancestor: Option<LiveNode<'_>>) -> bool {
    let Some(ancestor) = ancestor else {
        return false;
    };
    if node.EditingNodeFacts().tree_scope_id != ancestor.EditingNodeFacts().tree_scope_id {
        return false;
    }
    let mut parent = node.parentNode();
    while let Some(current) = parent {
        if current.Index() == ancestor.Index() {
            return true;
        }
        parent = current.parentNode();
    }
    false
}
/// Retains the source first/last and block-in-inline scan to preserve its null
/// result for anonymous wrappers. Only equality's block identity is published.
fn CreateInlineContentsFromBlockFlow(
    flow: &LayoutBlockFlow,
    target: &LayoutObject,
) -> Option<EditingInlineContentsBlockIdentity> {
    debug_assert!(flow.ChildrenInline());
    debug_assert!(target.NonPseudoDOMNodeHandle().is_some());
    let mut object = flow.FirstChild();
    let mut before: *const LayoutObject = std::ptr::null();
    let mut first: *const LayoutObject = std::ptr::null();
    let mut last: *const LayoutObject = std::ptr::null();
    while let Some(current) = unsafe { object.as_ref() } {
        if current.NonPseudoDOMNodeHandle().is_some() {
            last = object;
            if first.is_null() {
                first = object;
            }
        }
        if std::ptr::eq(current, target) {
            last = first;
            break;
        }
        if current.IsFloatingOrOutOfFlowPositioned()
            && current
                .GetDOMNode()
                .is_some_and(|node| NodeIsDescendantOf(node, target.GetDOMNode()))
        {
            last = first;
            break;
        }
        if current.IsBlockInInline() {
            if target.IsDescendantOf(current) {
                last = first;
                break;
            }
            before = object;
            first = std::ptr::null();
            last = std::ptr::null();
        }
        object = NextForInlineContents(current, flow);
    }
    if first.is_null() {
        if flow.NonPseudoDOMNodeHandle().is_none()
            && RuntimeEnabledFeatures::CreateInlineContentsAnonymousBlockEnabled()
        {
            return None;
        }
        return Some(EditingInlineContentsBlockIdentity {
            owner: Persistent::from_ptr(flow as *const _ as *mut _),
            before: None,
            first: None,
            last: None,
            after: None,
        });
    }
    let mut after: *const LayoutObject = std::ptr::null();
    while let Some(current) = unsafe { object.as_ref() } {
        if current.IsBlockInInline() {
            after = object;
            break;
        }
        if current.NonPseudoDOMNodeHandle().is_some() {
            last = object;
        }
        object = NextForInlineContents(current, flow);
    }
    debug_assert!(!last.is_null());
    debug_assert!(before.is_null() || unsafe { &*before }.IsBlockInInline());
    debug_assert!(after.is_null() || unsafe { &*after }.IsBlockInInline());
    let flow_object: &LayoutObject = flow;
    debug_assert!(unsafe { &*first }.IsDescendantOf(flow_object));
    debug_assert!(unsafe { &*last }.IsDescendantOf(flow_object));
    Some(EditingInlineContentsBlockIdentity {
        owner: Persistent::from_ptr(flow as *const _ as *mut _),
        before: (!before.is_null()).then(|| Persistent::from_ptr(before as *mut _)),
        first: Some(Persistent::from_ptr(first as *mut _)),
        last: Some(Persistent::from_ptr(last as *mut _)),
        after: (!after.is_null()).then(|| Persistent::from_ptr(after as *mut _)),
    })
}
impl LayoutNode<'_> {
    /// Native ComputeInlineContentsFromNode. Source UA-shadow adjustment uses
    /// the canonical DOM facts supplied with this node, including non-control
    /// UA roots; the text-control-specific native control_host_ is not reused.
    pub fn EditingInlineContentsBlockIdentity(&self) -> Option<EditingInlineContentsBlockIdentity> {
        let _scope = crate::layout_engine::LayoutPassScope::new(
            &self.output.engine.algorithms_,
            &self.output.engine.objects_,
        );
        let node = self.object.NonPseudoDOMNode()?;
        let object = unsafe { LayoutObjectFromNode(node).as_ref() }?;
        let flow = ComputeInlineContentsAsBlockFlow(object)?;
        if flow.IsAnonymous() {
            if let Some(host_id) = node.EditingNodeFacts().user_agent_shadow_host_id {
                let host = self.output.engine.tree_.as_ref()?.OutputNode(host_id)?;
                return CreateInlineContentsFromBlockFlow(flow, host);
            }
        }
        CreateInlineContentsFromBlockFlow(flow, object)
    }
}
