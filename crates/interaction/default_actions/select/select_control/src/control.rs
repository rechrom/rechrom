//! Blink SelectType transactions over live DOM state. Frame bindings are
//! retained for the Document. A control borrows its event services per call.
use crate::{
    element::HTMLSelectElement, IListBoxSelectionEngine, IListBoxSelectionOwner,
    IMenuListSelectionEngine, ISelectPopupHost, ISelectPopupOwner, InteractionDocument,
    ListBoxSelectionInput, ListBoxSelectionState, MenuListActiveOptionState,
    MenuListSelectionInput, SelectControlInput, SelectPopupInput, SkipDirection,
};
use dom::{
    dom_mutation::{DOMMutation, DOMMutationType},
    persistent_document::DOMNode,
    Document,
};
use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
use interaction_type_ahead::{TypeAhead, TypeAheadDataSource};
use std::{cell::RefCell, rc::Rc};

/// Borrow the live node only for this read; the returned value cannot borrow it.
fn ReadNode<R>(
    document: &InteractionDocument,
    id: u64,
    read: impl FnOnce(&Document, &DOMNode, usize) -> R,
) -> Option<R> {
    let owner = document.borrow();
    let document = owner.GetDocument();
    let index = document.FindNodeById(id)?;
    Some(read(document, document.Node(index), index))
}

fn HasAttribute(document: &InteractionDocument, id: u64, name: &str) -> bool {
    ReadNode(document, id, |_, node, _| {
        node.FindAttribute(name).is_some()
    })
    .unwrap_or(false)
}
fn IsDisabledFormControl(document: &InteractionDocument, id: u64) -> bool {
    ReadNode(document, id, |document, _, index| {
        document.IsDisabledFormControl(index)
    })
    .unwrap_or(false)
}

/// The select controls' frame: its identity, the frame tree's FrameHost and
/// the Document (root node) the controls belong to.
#[derive(Clone)]
struct SelectFrame {
    frame: interaction_hit_testing::frame::InteractionFrameId,
    host: Rc<dyn interaction_hit_testing::frame::FrameHost>,
    document: dom::Node,
}

#[derive(Default)]
pub struct SelectControlState {
    select_host: RefCell<Option<Rc<dyn crate::host::SelectControlHost>>>,
    /// The Document's SelectType lifecycle owner (the attribute lifecycle
    /// holds it weakly).
    select_lifecycle: RefCell<Option<Rc<dyn dom::attribute_lifecycle::SelectControlLifecycle>>>,
    /// The select controls' Document's frame (its root node), read through
    /// the frame tree's FrameHost for the LayoutObject facts SelectType reads.
    select_frame: RefCell<Option<SelectFrame>>,
    selects: RefCell<foundation::IdMap<u64, RetainedSelectState>>,
}
// HTMLSelectElement keeps the TypeAhead session when the SelectType changes.
// Only the active subtype owns state, including its outstanding weak tasks.
struct RetainedSelectState {
    subtype: SelectType,
    type_ahead: Rc<TypeAhead>,
}
#[derive(Clone)]
pub(crate) enum SelectType {
    Menu(Rc<MenuListActiveOptionState>),
    ListBox(Rc<ListBoxSelectionState>),
}
impl SelectType {
    fn new(menu: bool) -> Self {
        if menu {
            Self::Menu(Rc::default())
        } else {
            Self::ListBox(Rc::default())
        }
    }
}

impl SelectControlState {
    pub fn HasHost(&self) -> bool {
        self.select_host.borrow().is_some()
    }
    pub fn TypeAheadSettings(&self) -> Option<InteractionTextSettings> {
        let host = self.select_host.borrow().clone()?;
        host.TextSettings()
    }
    /// Document::ExistingAXObjectCache() is present (a turn borrow of the
    /// SelectControlHost).
    pub fn HasExistingAXObjectCache(&self) -> bool {
        let host = self.select_host.borrow().clone();
        host.is_some_and(|host| host.HasExistingAXObjectCache())
    }
    /// Binds the Document's select controls: their frame services, the
    /// Document's SelectType lifecycle owner (kept here; the Document's
    /// attribute lifecycle holds it weakly) and the frame view they read.
    pub fn SetSelectControlHost(
        &self,
        document: &InteractionDocument,
        host: Rc<dyn crate::host::SelectControlHost>,
        lifecycle: Rc<dyn dom::attribute_lifecycle::SelectControlLifecycle>,
        frame: interaction_hit_testing::frame::InteractionFrameId,
        frame_host: Rc<dyn interaction_hit_testing::frame::FrameHost>,
    ) {
        let root = {
            let owner = document.borrow();
            owner
                .GetDocument()
                .AttributeLifecycle()
                .BindSelectControl(Rc::downgrade(&lifecycle));
            owner.GetDocument().RootHandle()
        };
        // Node IDs and subtype caches belong to the attached Document.
        if self
            .select_frame
            .borrow()
            .as_ref()
            .is_some_and(|old| old.document != root)
        {
            self.selects.borrow_mut().clear();
        }
        *self.select_host.borrow_mut() = Some(host);
        *self.select_lifecycle.borrow_mut() = Some(lifecycle);
        *self.select_frame.borrow_mut() = Some(SelectFrame {
            frame,
            host: frame_host,
            document: root,
        });
    }
    /// One read of the select controls' frame view while it still holds
    /// their Document; None otherwise (LocalFrame::GetDocument changed).
    fn ReadSelectFrameView<T>(
        &self,
        read: impl FnOnce(&interaction_hit_testing::frame::FrameView<'_>) -> T,
    ) -> Option<T> {
        let frame = self.select_frame.borrow().clone()?;
        (*frame.host)
            .ReadFrameView(frame.frame, |view| {
                (view.dom.GetDocument().RootHandle() == frame.document).then(|| read(view))
            })
            .ok()
            .flatten()
    }
    pub(crate) fn Select(&self, id: u64, menu: bool) -> (SelectType, Rc<TypeAhead>) {
        let mut owners = self.selects.borrow_mut();
        let entry = owners.entry(id).or_insert_with(|| RetainedSelectState {
            subtype: SelectType::new(menu),
            type_ahead: Rc::new(TypeAhead::new()),
        });
        if matches!(entry.subtype, SelectType::Menu(_)) != menu {
            entry.subtype = SelectType::new(menu);
        }
        (entry.subtype.clone(), entry.type_ahead.clone())
    }
    /// Mutations can arrive before the first interaction. Only an existing
    /// list box can hold a pending scroll or a selection snapshot.
    pub(crate) fn ListBoxState(&self, id: u64) -> Option<Rc<ListBoxSelectionState>> {
        match &self.selects.borrow().get(&id)?.subtype {
            SelectType::ListBox(state) => Some(state.clone()),
            SelectType::Menu(_) => None,
        }
    }
    // Source HTMLSelectElement::DispatchBlurEvent, cc:1159. Drop the map
    // borrow before the focus transaction proceeds into author callbacks.
    pub(crate) fn ResetSelectTypeAheadForBlur(&self, id: u64) {
        let session = self.selects.borrow().get(&id).map(|s| s.type_ahead.clone());
        if let Some(session) = session {
            session.ResetSession();
        }
    }
    // Drop the state borrow before focus can reenter the host.
    pub(crate) fn PopupHost(&self) -> Option<Rc<dyn ISelectPopupHost>> {
        let host = self.select_host.borrow().clone()?;
        Some(host)
    }
    /// HTMLSelectElement::VisibleBoundsInLocalRoot (Element::
    /// VisibleBoundsInLocalRoot) after the caller's style and layout update:
    /// the select's visible box in its frame, mapped through each frame
    /// owner up to the local root, in CSS pixels. None when the select is
    /// not rendered or the frame shows another Document.
    pub(crate) fn SelectVisibleBoundsInLocalRoot(
        &self,
        select: u64,
    ) -> Option<interaction_output::core::page::popup_menu::PopupMenuAnchor> {
        let frame = self.select_frame.borrow().clone()?;
        let (mut rect, zoom) = (*frame.host)
            .ReadFrameView(frame.frame, |view| {
                if view.dom.GetDocument().RootHandle() != frame.document {
                    return None;
                }
                let rect = view.LayoutOutput()?.Node(select)?.VisibleBoundsInFrame()?;
                Some((rect, view.view.layout_zoom_factor))
            })
            .ok()
            .flatten()?;
        // LocalFrameView::ConvertToRootFrame: through each frame owner's
        // embedded content box and its parent's clip chain.
        let mut current = frame.frame;
        while let Some(parent) = frame.host.Parent(current) {
            let owner = frame.host.OwnerElement(current)?.Id();
            rect = (*frame.host)
                .ReadFrameView(parent, |view| {
                    view.LayoutOutput()?
                        .Node(owner)?
                        .EmbeddedContentVisibleRectInFrame(rect)
                })
                .ok()
                .flatten()?;
            current = parent;
        }
        let zoom = zoom.max(f64::MIN_POSITIVE);
        Some(
            interaction_output::core::page::popup_menu::PopupMenuAnchor {
                x: f64::from(rect.x()) / zoom,
                y: f64::from(rect.y()) / zoom,
                width: f64::from(rect.width()) / zoom,
                height: f64::from(rect.height()) / zoom,
            },
        )
    }
}
/// The DOM collection is borrowed from its existing retained owner at each
/// operation. This adapter carries identity and transaction capabilities only.
pub(crate) struct PageSelectOperations<'a, 'b> {
    pub(crate) c: &'a SelectControlInput<'b>,
    pub(crate) node: u64,
    pub(crate) subtype: SelectType,
    pub(crate) menu: &'a dyn IMenuListSelectionEngine,
    pub(crate) popup: &'a dyn crate::ISelectPopupEngine,
    pub(crate) list_box: &'a dyn IListBoxSelectionEngine,
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn MenuInput(&self) -> Option<MenuListSelectionInput<'_>> {
        let SelectType::Menu(state) = &self.subtype else {
            return None;
        };
        Some(MenuListSelectionInput {
            node: self.node,
            owner: self,
            state,
        })
    }
    pub(crate) fn ListBoxInput(&self) -> Option<ListBoxSelectionInput<'_>> {
        let SelectType::ListBox(state) = &self.subtype else {
            return None;
        };
        Some(ListBoxSelectionInput {
            node: self.node,
            owner: self,
            autoscroll: self.c.autoscroll,
            state,
        })
    }
    // LayoutTheme h:168-169; LayoutThemeMac h:50-51.
    pub(crate) fn PopsMenuByArrowKeys(&self) -> bool {
        self.c.open_select_with_arrows
    }

    pub(crate) fn PopsMenuByReturnKey(&self) -> bool {
        !self.PopsMenuByArrowKeys()
    }

    pub(crate) fn UsesMetaAccelerator(&self) -> bool {
        self.c.meta_accelerator
    }
    fn Host(&self) -> Rc<dyn crate::host::SelectControlHost> {
        self.c
            .state
            .select_host
            .borrow()
            .clone()
            .expect("current Document select host")
    }
    fn NotifyAccessibility(&self, notification: crate::host::SelectAccessibilityNotification) {
        if !self.c.state.HasExistingAXObjectCache() {
            return;
        }
        self.c
            .frame
            .EmitOutput(interaction_output::ChromeEffect::ControlAccessibility {
                document: self.c.DocumentIdentity(),
                notification,
            });
    }
    fn Inner(&self) -> Option<u64> {
        ReadNode(self.c.document, self.node, |document, _, select| {
            document
                .SelectInnerElement(select)
                .map(|inner| document.Node(inner).Id())
        })
        .flatten()
    }
    fn OwnsOption(&self, option: u64) -> bool {
        ReadNode(self.c.document, option, |d, _, index| {
            d.OptionOwnerSelect(index)
                .is_some_and(|select| d.Node(select).Id() == self.node)
        })
        .unwrap_or(false)
    }
    pub(crate) fn Collection(&self) -> Option<Rc<dom::persistent_document::DOMSelectCollection>> {
        ReadNode(self.c.document, self.node, |d, _, select| {
            d.SelectCollection(select)
        })
    }
    fn Mutate(&self, mutation_type: DOMMutationType, id: u64, value: bool) {
        self.c.frame.EmitMutation(&DOMMutation {
            mutation_type,
            target_node_id: id,
            bool_value: value,
            ..Default::default()
        });
    }
    /// Node::GetLayoutObject() is not null, read from the frame's view.
    fn HasLayout(&self, id: u64) -> bool {
        self.c
            .state
            .ReadSelectFrameView(|view| {
                view.layout
                    .EventRegistry()
                    .EventRegistryLayout(Some(id))
                    .is_some()
            })
            .unwrap_or(false)
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn Same(&self, a: Option<&u64>, b: Option<&u64>) -> bool {
        a == b
    }
    pub(crate) fn DisplayNone(&self, option: &u64) -> bool {
        ReadNode(self.c.document, *option, |d, _, i| {
            d.ResolvedStyleFor(i)
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| s.Display() == style_values::style_constants::EDisplay::kNone)
        })
        .unwrap_or(true)
    }
    pub(crate) fn UsesMenuList(&self) -> bool {
        ReadNode(self.c.document, self.node, |d, _, i| {
            d.SelectUsesMenuList(i)
        })
        .unwrap_or(true)
    }
    pub(crate) fn LastOnChangeOption(&self) -> Option<u64> {
        ReadNode(self.c.document, self.node, |d, _, i| {
            d.SelectLastOnChangeOption(i).map(|o| d.Node(o).Id())
        })
        .flatten()
    }
    pub(crate) fn OptionHasOwnerSelect(&self, option: &u64) -> bool {
        ReadNode(self.c.document, *option, |d, _, index| {
            d.OptionOwnerSelect(index).is_some()
        })
        .unwrap_or(false)
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn HasLayoutObject(&self) -> bool {
        self.HasLayout(self.node)
    }
    pub(crate) fn IsAppearanceBase(&self) -> bool {
        ReadNode(self.c.document, self.node, |d, _, i| {
            d.ResolvedStyleFor(i)
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| d.SelectSupportsBaseAppearance(i, s.EffectiveAppearance()))
        })
        .unwrap_or(false)
    }
    pub(crate) fn SetUserHasEditedTheField(&self) {
        self.Mutate(DOMMutationType::kSetControlUserEdited, self.node, true);
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn SetSelectionAutofillState(&self, state: u8) {
        self.c.frame.EmitMutation(&DOMMutation {
            mutation_type: DOMMutationType::kSetControlAutofillState,
            target_node_id: self.node,
            autofill_state: match state {
                1 => dom::DOMAutofillState::kPreviewed,
                2 => dom::DOMAutofillState::kAutofilled,
                _ => dom::DOMAutofillState::kNotFilled,
            },
            ..Default::default()
        });
    }
    pub(crate) fn UpdateSelectedcontentsSingle(&self, option: Option<&u64>) {
        self.c.frame.EmitMutation(&DOMMutation {
            mutation_type: DOMMutationType::kUpdateSelectSelectedcontents,
            target_node_id: self.node,
            child_node_id: option.copied().unwrap_or(0),
            bool_value: false,
            ..Default::default()
        });
    }
    pub(crate) fn UpdateSelectedcontentsMultiple(&self) {
        self.c.frame.EmitMutation(&DOMMutation {
            mutation_type: DOMMutationType::kUpdateSelectSelectedcontents,
            target_node_id: self.node,
            bool_value: true,
            ..Default::default()
        });
    }
    pub(crate) fn DidSelectOption(&self, option: Option<u64>, flags: u32, update_popup: bool) {
        if self.UsesMenuList() {
            if let Some(input) = self.MenuInput() {
                self.menu.DidSelectOption(
                    &input,
                    option,
                    flags & crate::element::kDispatchInputAndChangeEventFlag != 0,
                    update_popup,
                );
            }
        } else if let Some(input) = self.ListBoxInput() {
            self.list_box.DidSelectOption(
                &input,
                option,
                flags & crate::element::kDeselectOtherOptionsFlag != 0,
            );
        }
    }
    pub(crate) fn UpdateOptionMutationObserver(&self, option: &u64) {
        self.Mutate(
            DOMMutationType::kUpdateOptionMutationObserver,
            *option,
            false,
        );
    }
    pub(crate) fn DocumentIsActive(&self) -> bool {
        ReadNode(self.c.document, self.node, |d, _, _| d.IsActive()).unwrap_or(false)
    }
    pub(crate) fn DidChangeSelectionInSelectControl(&self) {
        self.c.frame.EmitOutput(
            interaction_output::ChromeEffect::DidChangeSelectionInSelectControl {
                document: self.c.DocumentIdentity(),
                select: self.node,
            },
        );
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn WillBeDestroyed(&self) -> bool {
        !ReadNode(self.c.document, self.node, |document, _, select| {
            document.IsActive()
                && document.IsConnectedToDocument(select)
                && document.SelectUsesMenuList(select)
        })
        .unwrap_or(false)
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn PopupInput(&self) -> SelectPopupInput<'_> {
        SelectPopupInput {
            picker: self.c.frame,
            node: self.node,
            document: self.c.document,
            owner: self,
        }
    }
    /// HTMLSelectElement::SetIndexToSelectOnCancel (html_select_element.cc:
    /// 1687-1690).
    fn SetIndexToSelectOnCancel(&self, index: i32) {
        {
            let mut owner = self.c.document.borrow_mut();
            let document = owner.GetDocumentMut();
            if let Some(select) = document.FindNodeById(self.node) {
                document.SetSelectIndexToSelectOnCancel(select, index);
            }
        }
        self.UpdateTextStyleAndContent();
    }
}

impl ISelectPopupOwner for PageSelectOperations<'_, '_> {
    fn PopupHost(&self) -> Rc<dyn ISelectPopupHost> {
        self.Host()
    }
    fn CanOpenPopup(&self) -> bool {
        self.HasLayoutObject() && !self.WillBeDestroyed() && !self.IsDisabledFormControl()
    }
    /// MenuListSelectType::PickerIsPopover (select_type.cc:744-759).
    fn PickerIsPopover(&self) -> bool {
        let base_picker = ReadNode(self.c.document, self.node, |d, _, select| {
            let host_base = d
                .ResolvedStyleFor(select)
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| d.SelectSupportsBaseAppearance(select, s.EffectiveAppearance()));
            let computed_picker_support = d
                .SelectPickerElement(select)
                .and_then(|picker| d.ResolvedStyleFor(picker))
                .and_then(|s| s.ComputedStyle())
                .map(|s| d.SelectSupportsBaseAppearance(select, s.EffectiveAppearance()));

            // select_type.cc:728-759. Use cached appearance when display:none
            // has discarded the computed picker style.
            host_base
                && computed_picker_support
                    .unwrap_or_else(|| d.SelectCachedBasePickerAppearance(select))
        })
        .unwrap_or(false);
        base_picker || (self.IsMultiple() && !self.c.use_touch_select_menu)
    }
    /// select_->Focus with FocusTrigger::kUserGesture
    /// (select_type.cc:487-490 for a mouse press, 577 for a key).
    fn FocusForPopup(&self, mouse: bool) {
        self.c.frame.FocusForSelect(self.node, mouse);
    }
    /// HTMLSelectElement::VisibleBoundsInLocalRoot, in CSS pixels.
    fn VisibleBoundsInLocalRoot(
        &self,
    ) -> Option<interaction_output::core::page::popup_menu::PopupMenuAnchor> {
        self.c.state.SelectVisibleBoundsInLocalRoot(self.node)
    }
    /// EventHandler::HandleTargetedMouseEvent(owner, event, type) of
    /// InternalPopupMenu::SetValueAndClosePopup (internal_popup_menu.cc:
    /// 646-669): a trusted, bubbling mouse event at the select.
    fn DispatchPopupMouseEvent(&self, kind: &str) {
        self.c.frame.DispatchPopupMouseEvent(self.node, kind);
    }

    /// MenuListSelectType::SaveLastSelection (select_type.cc:987-989).
    fn SaveLastSelection(&self) {
        self.SetLastOnChangeOption(self.SelectedOption().as_ref());
    }
    /// HTMLSelectElement::SelectOptionByPopup (html_select_element.cc:
    /// 1697-1721).
    fn SelectOptionByPopup(&self, list_index: i32) {
        let option = usize::try_from(list_index)
            .ok()
            .and_then(|index| self.ListOption(index));
        self.SelectOptionByPopupIdentity(option);
    }
}

impl PageSelectOperations<'_, '_> {
    pub(crate) fn SelectOptionByPopupIdentity(&self, option: Option<u64>) {
        // Check to ensure a page navigation has not occurred while the popup
        // was up.
        if !self.DocumentIsActive() {
            return;
        }
        self.SetIndexToSelectOnCancel(-1);
        // Bail out if this index is already the selected one.
        if self.Same(option.as_ref(), self.SelectedOption().as_ref()) {
            return;
        }
        HTMLSelectElement::SelectOptionWithOperations(
            self,
            option,
            crate::element::USER_SELECTION_FLAGS,
            0,
        );
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn DefaultSelected(&self, option: &u64) -> bool {
        HasAttribute(self.c.document, *option, "selected")
    }
    pub(crate) fn SetDirtyState(&self, option: &u64, dirty: bool) {
        self.Mutate(DOMMutationType::kSetOptionDirty, *option, dirty);
    }
    pub(crate) fn Size(&self) -> u32 {
        ReadNode(self.c.document, self.node, |d, _, i| d.SelectSize(i)).unwrap_or(0)
    }
    pub(crate) fn SetLastOnChangeOption(&self, option: Option<&u64>) {
        self.c.frame.EmitMutation(&DOMMutation {
            mutation_type: DOMMutationType::kSetSelectLastOnChangeOption,
            target_node_id: self.node,
            child_node_id: option.copied().unwrap_or(0),
            ..Default::default()
        });
    }
    pub(crate) fn UpdateTextStyleAndContent(&self) {
        if !self.UsesMenuList() {
            return;
        }
        if let Some(input) = self.MenuInput() {
            self.menu.UpdateTextStyleAndContent(&input);
        }
    }
    pub(crate) fn SetResetNeedsValidityCheck(&self) {
        self.SetNeedsValidityCheck();
    }
    pub(crate) fn BaseResetImpl(&self) {
        self.Mutate(DOMMutationType::kSetControlUserEdited, self.node, false);
    }
}
// A menu borrows the same collection, selection mutation and frame as
// HTMLSelectElement. No DOM borrow crosses a script or embedder callback.
impl crate::IMenuListSelectionOwner for PageSelectOperations<'_, '_> {
    fn SelectedListIndex(&self) -> i32 {
        self.SelectedOption().map_or(-1, |o| self.ListIndex(&o))
    }
    fn ListLength(&self) -> i32 {
        self.ListLen() as i32
    }
    fn NextSelectableOption(&self, index: i32, offset: i32) -> Option<u64> {
        let direction = match offset.cmp(&0) {
            std::cmp::Ordering::Less => SkipDirection::kSkipBackwards,
            std::cmp::Ordering::Greater => SkipDirection::kSkipForwards,
            std::cmp::Ordering::Equal => return None,
        };
        crate::selection::NextValidOptionWithOperations(
            self,
            index,
            direction,
            offset.saturating_abs(),
        )
    }
    fn SelectMenuOption(&self, option: u64) {
        HTMLSelectElement::SelectMenuOptionWithOperations(self, option);
    }
    fn LastOnChangeOption(&self) -> Option<u64> {
        PageSelectOperations::LastOnChangeOption(self)
    }
    fn SetLastOnChangeOption(&self, option: Option<u64>) {
        PageSelectOperations::SetLastOnChangeOption(self, option.as_ref());
    }
    fn RefreshLabel(&self) {
        self.UpdateTextStyleAndContent();
    }
    fn InvalidateValidity(&self) {
        self.SetNeedsValidityCheck();
    }
    fn DispatchInputAndChange(&self) {
        self.DispatchInputEvent();
        self.DispatchChangeEvent();
    }
    fn CanNotifyActiveOption(&self) -> bool {
        let SelectType::Menu(state) = &self.subtype else {
            return false;
        };
        self.HasLayoutObject() && !self.WillBeDestroyed()
            && self.c.state.HasExistingAXObjectCache()
            && self.c.state.selects.borrow().get(&self.node).is_some_and(|entry| {
                matches!(&entry.subtype, SelectType::Menu(active) if Rc::ptr_eq(active, state))
            })
    }
    fn OptionIndex(&self, option: u64) -> i32 {
        self.Index(&option)
    }
    fn OptionAtListIndex(&self, index: usize) -> Option<u64> {
        self.ListOption(index)
    }
    fn NotifyActiveOptionChanged(&self, previous: Option<u64>) {
        self.c
            .frame
            .EmitOutput(interaction_output::ChromeEffect::ControlAccessibility {
                document: self.c.DocumentIdentity(),
                notification:
                    crate::host::SelectAccessibilityNotification::ActiveMenuOptionChanged {
                        select: self.node,
                        previous,
                    },
            });
    }
    fn IndexToSelectOnCancel(&self) -> i32 {
        ReadNode(self.c.document, self.node, |document, _, select| {
            document.SelectIndexToSelectOnCancel(select)
        })
        .unwrap_or(-1)
    }
    fn IsAppearanceBase(&self) -> bool {
        PageSelectOperations::IsAppearanceBase(self)
    }
    fn MultipleSelection(&self) -> Option<(usize, Option<u64>)> {
        if !self.IsMultiple() {
            return None;
        }
        ReadNode(self.c.document, self.node, |doc, _, select| {
            let collection = doc.SelectCollection(select);
            let mut selected = collection
                .OptionNodeIds()
                .iter()
                .copied()
                .filter(|&option| {
                    doc.FindNodeById(option)
                        .is_some_and(|id| doc.OptionSelected(id))
                });
            let first = selected.next();
            (usize::from(first.is_some()) + selected.count(), first)
        })
    }
    fn SetOptionStyle(
        &self,
        style: foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
    ) {
        if let Some(owner) = ReadNode(self.c.document, self.node, |document, _, select| {
            document.SelectOptionStyleOwner(select)
        }) {
            *owner.borrow_mut() = style;
        }
    }
    fn NativePopupIsVisible(&self) -> bool {
        ReadNode(self.c.document, self.node, |document, _, select| {
            document.SelectNativePopupIsVisible(select)
        })
        .unwrap_or(false)
    }
    fn UpdatePopupFromElement(&self) {
        self.c
            .frame
            .EmitOutput(interaction_output::ChromeEffect::UpdatePopupFromElement {
                document: self.c.DocumentIdentity(),
                select: self.node,
            });
    }
    fn SelectAutofillPopoverPreviewEnabled(&self) -> bool {
        ReadNode(self.c.document, self.node, |document, _, _| {
            document
                .SelectSourceFeatures()
                .select_autofill_popover_preview
        })
        .unwrap_or(false)
    }
    fn SuggestedOption(&self) -> Option<u64> {
        ReadNode(self.c.document, self.node, |document, _, select| {
            document
                .SelectSuggestedOption(select)
                .map(|option| document.Node(option).Id())
        })
        .flatten()
    }
    fn OptionTextIndentedToRespectGroupLabel(&self, option: &u64) -> Rc<[u16]> {
        ReadNode(self.c.document, *option, |document, _, option| {
            document.OptionTextIndentedToRespectGroupLabel(option)
        })
        .unwrap_or_else(|| Rc::from([]))
    }
    fn OptionStyle(
        &self,
        option: &u64,
    ) -> foundation::Persistent<layout_style::style::computed_style::ComputedStyle> {
        ReadNode(self.c.document, *option, |document, _, option| {
            document
                .ResolvedStyleFor(option)
                .map(|style| style.computed_style_owner.clone())
                .unwrap_or_default()
        })
        .unwrap_or_default()
    }
    fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        self.Host().MultipleOptionsSelectedText(count)
    }
    fn InnerStyle(
        &self,
    ) -> foundation::Persistent<layout_style::style::computed_style::ComputedStyle> {
        self.Inner()
            .map(|inner| self.OptionStyle(&inner))
            .unwrap_or_default()
    }
    fn InnerHasLayoutObject(&self) -> bool {
        self.Inner().is_some_and(|inner| self.HasLayout(inner))
    }
    fn SetInnerModifiedStyleOutsideStyleRecalc(
        &self,
        style: foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
    ) {
        self.SetInnerComputedStyle(style.clone());
        if let Some(inner) = self.Inner() {
            self.Host()
                .SetInnerModifiedStyleOutsideStyleRecalc(inner, style);
        }
    }
    fn SetInnerComputedStyle(
        &self,
        style: foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
    ) {
        let mut owner = self.c.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(select) = document.FindNodeById(self.node) {
            document.SetSelectInnerComputedStyle(select, style);
        }
    }
    fn SetInnerTextNodeValue(&self, text: Rc<[u16]>) {
        let text_node = self.Inner().and_then(|inner| {
            ReadNode(self.c.document, inner, |document, node, _| {
                node.Children()
                    .first()
                    .map(|&child| document.Node(child).Id())
            })
            .flatten()
        });
        if let Some(text_node) = text_node {
            self.c.frame.EmitMutation(&DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: text_node,
                utf16_value: Some(text),
                ..Default::default()
            });
        }
    }
    /// Node::GetLayoutBox() is not null, read from the frame's view.
    fn HasLayoutBox(&self) -> bool {
        let node = self.node;
        self.c
            .state
            .ReadSelectFrameView(|view| {
                view.LayoutOutput()
                    .and_then(|output| output.Node(node))
                    .is_some_and(|node| node.HitTestFacts().box_)
            })
            .unwrap_or(false)
    }
    fn AccessibilityTextChanged(&self) {
        self.NotifyAccessibility(crate::host::SelectAccessibilityNotification::TextChanged {
            select: self.node,
        });
    }
}
// Source HTMLSelectElement's TypeAheadDataSource, cc:1469-1483. List
// indices include optgroup/hr; disabled/non-option entries yield empty text.
impl TypeAheadDataSource for PageSelectOperations<'_, '_> {
    fn TextSettings(&self) -> Option<InteractionTextSettings> {
        self.c.state.TypeAheadSettings()
    }
    fn IndexOfSelectedOption(&self) -> i32 {
        HTMLSelectElement::TypeAheadSelectedListIndexWithOperations(self)
    }
    fn OptionCount(&self) -> i32 {
        HTMLSelectElement::TypeAheadOptionCountWithOperations(self)
    }
    fn OptionAtIndex(&self, index: i32) -> Rc<[u16]> {
        HTMLSelectElement::TypeAheadOptionAtIndexWithOperations(self, index)
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn TypeAheadCustomizablePopupVisible(&self) -> bool {
        ReadNode(self.c.document, self.node, |d, _, i| {
            d.SelectPopupIsVisible(i)
        })
        .unwrap_or(false)
            && self.PickerIsPopover()
    }
    pub(crate) fn OptionDisplayLabel(&self, option: &u64) -> Rc<[u16]> {
        ReadNode(self.c.document, *option, |d, _, i| {
            d.OptionDisplayLabelUTF16(i)
        })
        .unwrap_or_else(|| Rc::from([]))
    }
    pub(crate) fn FocusOptionWithScriptTrigger(&self, option: &u64) {
        self.c.frame.FocusWithScriptTrigger(*option);
    }
    pub(crate) fn TypeAheadListBoxOnChange(&self) {
        if !self.UsesMenuList() {
            if let Some(input) = self.ListBoxInput() {
                self.list_box.ListBoxOnChange(&input);
            }
        }
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn ValueForFormState(&self, option: &u64) -> Rc<[u16]> {
        ReadNode(self.c.document, *option, |document, _, index| {
            document.OptionValueUTF16(index)
        })
        .expect("resident form-state option")
    }
}

impl IListBoxSelectionOwner for PageSelectOperations<'_, '_> {
    fn FocusForSelection(&self) {
        self.c.frame.FocusForSelect(self.node, false);
    }
    fn IsDisabledFormControl(&self) -> bool {
        IsDisabledFormControl(self.c.document, self.node)
    }
    fn IsLiveListBox(&self) -> bool {
        let SelectType::ListBox(state) = &self.subtype else {
            return false;
        };
        // Reentrant focus or layout may have retired this SelectType even
        // when the element is now a list box again.
        let current = self.c.state.selects.borrow().get(&self.node).is_some_and(|entry| {
            matches!(&entry.subtype, SelectType::ListBox(active) if Rc::ptr_eq(active, state))
        });
        current
            && self.HasLayoutObject()
            && ReadNode(self.c.document, self.node, |doc, _, index| {
                doc.IsActive() && doc.IsConnectedToDocument(index) && !doc.SelectUsesMenuList(index)
            })
            .unwrap_or(false)
    }
    // EventTargetOption (select_type.cc:92-101). Preserve raw shadow targets
    // and recheck ownership after script, before applying selection.
    fn EventTargetOption(&self, target: Option<u64>) -> Option<u64> {
        ReadNode(self.c.document, target?, |doc, node, index| {
            // GestureManager dispatches to HitTestResult::InnerNode, which
            // can be the option's own light-DOM text. Mouse dispatch already
            // targets the element. Keep the event's raw target unchanged.
            let element = if node.Type() == dom::DOMNodeType::kText {
                node.Parent()?
            } else {
                index
            };
            let option = if doc.Node(element).IsHTMLElement("option") {
                element
            } else {
                doc.OwnerShadowHost(index)?
            };
            if !doc.Node(option).IsHTMLElement("option")
                || doc.Node(doc.OptionOwnerSelect(option)?).Id() != self.node
            {
                return None;
            }
            Some(doc.Node(option).Id())
        })
        .flatten()
    }

    fn NextValidOption(&self, index: i32, direction: SkipDirection, skip: i32) -> Option<u64> {
        crate::selection::NextValidOptionWithOperations(self, index, direction, skip)
    }
    fn DeselectItems(&self, exclude: Option<&u64>) {
        HTMLSelectElement::DeselectItemsWithoutValidationWithOperations(self, exclude);
    }
    fn BlockDirectionKeys(&self) -> (&'static str, &'static str) {
        ReadNode(self.c.document, self.node, |d, _, i| {
            let direction = d
                .ResolvedStyleFor(i)?
                .ComputedStyle()?
                .GetWritingDirection();
            let mapper = foundation::PhysicalToLogical::new(
                direction,
                "ArrowUp",
                "ArrowRight",
                "ArrowDown",
                "ArrowLeft",
            );
            Some((mapper.BlockEnd(), mapper.BlockStart()))
        })
        .flatten()
        .unwrap_or(("ArrowDown", "ArrowUp"))
    }
    fn Disabled(&self, option: &u64) -> bool {
        IsDisabledFormControl(self.c.document, *option)
    }
    fn DispatchChangeEvent(&self) {
        self.c.frame.DispatchChangeEvent(self.node);
    }
    fn DispatchInputEvent(&self) {
        self.c.frame.DispatchInputEvent(self.node);
    }
    fn Index(&self, option: &u64) -> i32 {
        self.Collection()
            .and_then(|c| c.OptionNodeIds().iter().position(|id| id == option))
            .map_or(-1, |i| i as i32)
    }
    fn IsFinishedParsingChildren(&self) -> bool {
        ReadNode(self.c.document, self.node, |document, _, select| {
            document.SelectIsFinishedParsingChildren(select)
        })
        .unwrap_or(false)
    }
    fn IsMultiple(&self) -> bool {
        HasAttribute(self.c.document, self.node, "multiple")
    }
    fn LastSelectedOption(&self) -> Option<u64> {
        (0..self.OptionLen())
            .rev()
            .map(|i| self.Option(i))
            .find(|o| self.Selected(o))
    }
    fn ListBoxSize(&self) -> i32 {
        let size = ReadNode(self.c.document, self.node, |d, _, i| d.SelectSize(i)).unwrap_or(0);
        if size >= 1 {
            size as i32
        } else {
            4
        }
    }
    fn ListIndex(&self, option: &u64) -> i32 {
        self.Collection()
            .and_then(|c| c.ListItemNodeIds().iter().position(|id| id == option))
            .map_or(-1, |i| i as i32)
    }
    fn ListLen(&self) -> usize {
        self.Collection().map_or(0, |c| c.ListItemNodeIds().len())
    }
    fn ListOption(&self, index: usize) -> Option<u64> {
        let id = *self.Collection()?.ListItemNodeIds().get(index)?;
        ReadNode(self.c.document, id, |_, n, _| n.IsHTMLElement("option"))
            .unwrap_or(false)
            .then_some(id)
    }
    fn ListboxActiveIndexChanged(&self) {
        self.NotifyAccessibility(
            crate::host::SelectAccessibilityNotification::ListboxActiveIndexChanged {
                select: self.node,
            },
        );
    }
    fn NotifyFormStateChanged(&self) {
        if self.DocumentIsActive() {
            // HTMLFormControlElementWithState::NotifyFormStateChanged.
            self.c.frame.EmitOutput(
                interaction_output::ChromeEffect::DidUpdateCurrentHistoryItem {
                    document: self.c.DocumentIdentity(),
                },
            );
        }
    }
    fn Option(&self, index: usize) -> u64 {
        self.Collection().expect("live select").OptionNodeIds()[index]
    }
    fn OptionHasLayout(&self, option: &u64) -> bool {
        self.HasLayout(*option)
    }
    fn OptionLen(&self) -> usize {
        self.Collection().map_or(0, |c| c.OptionNodeIds().len())
    }
    fn ScrollToOption(&self, option: Option<&u64>) {
        let Some(option) = option.copied() else {
            return;
        };
        // MenuList inherits SelectType's empty ScrollToOption virtual. The
        // list-box subtype owns the coalesced task and original option identity.
        let SelectType::ListBox(state) = &self.subtype else {
            return;
        };
        if self.UsesMenuList() || !state.QueueScrollToOption(option) {
            return;
        }
        let state = Rc::downgrade(state);
        let host = self.Host();
        let task_host = host.clone();
        let document = Rc::downgrade(self.c.document);
        let select_owner = ReadNode(self.c.document, self.node, |document, _, select| {
            document.NodeHandle(select)
        })
        .expect("live select");
        host.PostUserInteractionTask(Box::new(move || {
            let Some(option) = state.upgrade().and_then(|state| state.TakeScrollOption()) else {
                return;
            };
            let Some(document) = document.upgrade() else {
                return;
            };
            let select = {
                let owner = document.borrow();
                let document = owner.GetDocument();
                let Some(select) = document
                    .FindNodeById(select_owner.Id())
                    .filter(|&index| document.NodeHandle(index) == select_owner)
                else {
                    return;
                };
                let Some(option_index) = document.FindNodeById(option) else {
                    return;
                };
                if !document.IsConnectedToDocument(select)
                    || document.SelectUsesMenuList(select)
                    || document.OptionOwnerSelect(option_index) != Some(select)
                {
                    return;
                }
                document.Node(select).Id()
            };
            task_host.ScrollOptionIntoView(select, option);
        }));
    }
    fn Selected(&self, option: &u64) -> bool {
        ReadNode(self.c.document, *option, |d, _, i| d.OptionSelected(i)).unwrap_or(false)
    }
    fn SelectedOption(&self) -> Option<u64> {
        (0..self.OptionLen())
            .map(|i| self.Option(i))
            .find(|o| self.Selected(o))
    }
    fn SetDirty(&self, option: &u64) {
        self.Mutate(DOMMutationType::kSetOptionDirty, *option, true);
    }
    fn SetMultiSelectFocused(&self, option: &u64, focused: bool) {
        self.c.frame.SetMultiSelectFocused(*option, focused);
    }
    fn SetNeedsValidityCheck(&self) {
        self.Mutate(
            DOMMutationType::kSetControlNeedsValidityCheck,
            self.node,
            true,
        );
    }
    fn SetSelected(&self, option: &u64, selected: bool, skip_observer: bool) {
        self.c.frame.EmitMutation(&DOMMutation {
            mutation_type: DOMMutationType::kSetOptionSelectedState,
            target_node_id: *option,
            bool_value: selected,
            option_skip_mutation_observer: skip_observer,
            ..Default::default()
        });
    }
    fn SpatialNavigationEnabled(&self) -> bool {
        false
    }
    fn SubmitImplicitly(&self) {
        self.c.frame.SubmitImplicitly(self.node);
    }
}

impl crate::IOptionSelectionOwner for PageSelectOperations<'_, '_> {
    fn ChooseOption(&self, option: u64) -> bool {
        if !self.OwnsOption(option) || self.Disabled(&option) || self.IsDisabledFormControl() {
            return false;
        }
        HTMLSelectElement::SelectOptionFromPopoverPickerOrListbox(self, option);
        true
    }

    fn HidePopup(&self) {
        self.popup.HidePopup(&self.PopupInput());
    }

    fn PickerPress(&self) -> Option<(f32, f32)> {
        self.c
            .document
            .borrow()
            .GetDocument()
            .PopoverPickerPointerdown()
            .map(|(_, point)| point)
    }

    fn ClearPickerPress(&self) {
        self.c
            .document
            .borrow_mut()
            .GetDocumentMut()
            .SetPopoverPickerPointerdown(None);
    }

    fn IsInDialogMode(&self) -> bool {
        ReadNode(self.c.document, self.node, |d, _, i| {
            d.SelectIsInDialogMode(i)
        })
        .unwrap_or(false)
    }

    fn BlockKeys(&self) -> (&'static str, &'static str) {
        self.BlockDirectionKeys()
    }

    fn IsFocusable(&self, option: u64) -> bool {
        self.OwnsOption(option) && self.c.frame.OptionIsFocusable(option)
    }

    fn Focus(&self, option: u64) {
        if self.OwnsOption(option) {
            self.c.frame.FocusForSelect(option, false);
        }
    }

    // HTMLOptionElement::IsVisibleInViewport (html_option_element.cc:700-714).
    fn IsVisibleInViewport(&self, option: u64) -> bool {
        self.c
            .state
            .ReadSelectFrameView(|view| {
                let d = view.dom.GetDocument();
                let select = d.FindNodeById(self.node)?;
                let container = if d.SelectUsesMenuList(select) {
                    d.Node(d.SelectPickerElement(select)?).Id()
                } else {
                    self.node
                };
                let output = view.LayoutOutput()?;
                let list = output.Node(container)?.PixelSnappedBoundingBox();
                let bounds = output.Node(option)?.PixelSnappedBoundingBox();
                Some(bounds.y() >= list.y() && bounds.bottom() <= list.bottom())
            })
            .flatten()
            .unwrap_or(false)
    }

    fn ScrollOption(&self, option: u64, alignment: crate::OptionScroll) {
        if self.OwnsOption(option) {
            self.Host().ScrollOptionForPageKey(option, alignment);
        }
    }
}
