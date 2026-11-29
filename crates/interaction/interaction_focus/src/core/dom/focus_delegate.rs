// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: element.cc:8339-8403; container_node.cc:1873-1901;
// html_dialog_element.cc:58-111,672-705.
// Traversal operations borrow the existing DOM/flat-tree owner one node at a
// time. These routines never retain a copied subtree or computed style.
/// The DOM / flat-tree and focusability reads of the focus-delegate lookups
/// (Element::GetFocusableArea / GetFocusDelegate, ContainerNode::
/// GetAutofocusDelegate).
pub trait FocusDelegateTree {
    fn ShadowRoot(&self, node: u64) -> Option<u64>;
    fn ShadowRootIsUserAgent(&self, root: u64) -> bool;
    fn DelegatesFocus(&self, node: u64) -> bool;
    fn FocusedElement(&self) -> Option<u64>;
    fn ShadowIncludingInclusiveAncestor(&self, ancestor: u64, node: u64) -> bool;
    fn NextElement(&self, root: u64, after: Option<u64>) -> Option<u64>;
    fn FirstFlatChild(&self, node: u64) -> Option<u64>;
    fn NextFlatNode(&self, node: u64, root: u64, skip_children: bool) -> Option<u64>;
    fn IsElement(&self, node: u64) -> bool;
    fn IsDialog(&self, node: u64) -> bool;
    fn IsAutofocusable(&self, node: u64) -> bool;
    fn IsFocusable(&self, node: u64) -> bool;
    fn AdjustedTabIndex(&self, node: u64) -> i32;
}
/// The dialog focus steps' writes. The steps read the Document through a
/// [`FocusDelegateTree`] that borrows it per query (the Document's
/// `DocumentFocusDelegates`), so these writes run between the reads.
pub trait FocusDelegateEnvironment {
    fn Connected(&self, node: u64) -> bool;
    fn SetPreviousFocus(&self, dialog: u64, focused: Option<u64>);
    fn Focus(&self, node: u64);
    fn ClearFocusedElement(&self);
    fn IsModal(&self, node: u64) -> bool;
    fn FinalizeAutofocus(&self, node: u64);
}

// Source: element.cc:8345-8370.
pub fn GetFocusableArea<E: FocusDelegateTree + ?Sized>(
    e: &E,
    node: u64,
    in_descendant_traversal: bool,
) -> Option<u64> {
    if !e.DelegatesFocus(node) {
        return None;
    }
    if let Some(focused) = e
        .FocusedElement()
        .filter(|&focused| e.ShadowIncludingInclusiveAncestor(node, focused))
    {
        return Some(focused);
    }
    GetFocusDelegate(e, node, in_descendant_traversal)
}

// Source: container_node.cc:1873-1901.
pub fn GetAutofocusDelegate<E: FocusDelegateTree + ?Sized>(e: &E, root: u64) -> Option<u64> {
    let mut element = e.NextElement(root, None);
    while let Some(node) = element {
        if e.IsAutofocusable(node) {
            let area = if e.IsFocusable(node) {
                Some(node)
            } else {
                GetFocusableArea(e, node, false)
            };
            if area.is_some() {
                return area;
            }
        }
        element = e.NextElement(root, Some(node));
    }
    None
}

// Source: element.cc:8372-8403. The parameter participates in the source
// virtual call chain; the current source body forwards it only recursively.
pub fn GetFocusDelegate<E: FocusDelegateTree + ?Sized>(
    e: &E,
    node: u64,
    _in_descendant_traversal: bool,
) -> Option<u64> {
    let shadow = e.ShadowRoot(node);
    if shadow.is_some_and(|root| !e.ShadowRootIsUserAgent(root) && !e.DelegatesFocus(node)) {
        return None;
    }
    let root = if e.DelegatesFocus(node) {
        shadow.expect("delegating host retains ShadowRoot")
    } else {
        node
    };
    if let Some(delegate) = GetAutofocusDelegate(e, root) {
        return Some(delegate);
    }
    let mut descendant = e.NextElement(root, None);
    while let Some(current) = descendant {
        if e.IsFocusable(current) && (!e.IsDialog(node) || e.AdjustedTabIndex(current) >= 0) {
            return Some(current);
        }
        if let Some(area) = GetFocusableArea(e, current, true) {
            return Some(area);
        }
        descendant = e.NextElement(root, Some(current));
    }
    None
}

// Source: html_dialog_element.cc:58-111. FlatTreeTraversal skips the children
// of nested dialogs, but still considers the nested dialog element itself.
pub fn SetFocusForDialogLegacy<T, E>(t: &T, e: &E, dialog: u64)
where
    T: FocusDelegateTree + ?Sized,
    E: FocusDelegateEnvironment + ?Sized,
{
    if !e.Connected(dialog) {
        return;
    }
    e.SetPreviousFocus(dialog, t.FocusedElement());
    let mut control = None;
    let mut node = t.FirstFlatChild(dialog);
    while let Some(current) = node {
        node = t.NextFlatNode(current, dialog, t.IsDialog(current));
        if !t.IsElement(current) {
            continue;
        }
        if t.IsAutofocusable(current) && t.IsFocusable(current) {
            control = Some(current);
            break;
        }
        if control.is_none() && t.IsFocusable(current) {
            control = Some(current);
        }
    }
    let control = control.unwrap_or(dialog);
    if t.IsFocusable(control) {
        e.Focus(control);
    } else {
        e.ClearFocusedElement();
    }
    e.FinalizeAutofocus(control);
}

// Source: html_dialog_element.cc:672-705.
pub fn SetFocusForDialog<T, E>(t: &T, e: &E, dialog: u64)
where
    T: FocusDelegateTree + ?Sized,
    E: FocusDelegateEnvironment + ?Sized,
{
    e.SetPreviousFocus(dialog, t.FocusedElement());
    let mut control = GetFocusDelegate(t, dialog, false);
    if t.IsAutofocusable(dialog) {
        control = Some(dialog);
    }
    let control = control.unwrap_or(dialog);
    if t.IsFocusable(control) {
        e.Focus(control);
    } else if e.IsModal(dialog) {
        e.ClearFocusedElement();
    }
    e.FinalizeAutofocus(control);
}
