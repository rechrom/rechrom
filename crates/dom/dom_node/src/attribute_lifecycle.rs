//! Synchronous attribute lifecycle across the embedding's RefCell boundary.
//! Attribute storage records typed facts while borrowed. The transaction owner
//! drains them immediately after releasing that borrow, before script reentry.
use crate::persistent_document::{ShareUTF16, SharedUTF16};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::{Rc, Weak},
};

#[derive(Clone, Copy, Debug)]
pub enum FormStateParsingKind {
    Control,
    Form,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttributeModificationReason {
    Directly,
    ByParser,
    ByCloning,
    ByMoveToNewDocument,
    BySynchronizationOfLazyAttribute,
}
#[derive(Clone, Debug)]
pub struct AttributeChange {
    pub node: u64,
    pub name: String,
    pub namespace: String,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    /// Original AtomicString values retained at the mutation commit point.
    pub old_value_utf16: Option<SharedUTF16>,
    pub new_value_utf16: Option<SharedUTF16>,
    pub reason: AttributeModificationReason,
    /// Source ParseAttribute's connection predicate at the setter call point,
    /// before an exclusively borrowed parser continues inserting this node.
    pub was_connected: bool,
}

/// HTMLElement/Dialog source lifecycle facts, drained by the synchronous
/// Interaction transaction after releasing the document storage borrow.
#[derive(Clone, Debug)]
pub enum PopupLifecycleChange {
    Attribute(AttributeChange),
    Removed(u64),
    DialogInserted(u64, bool),
}
pub trait AttributeLifecycle {
    fn IntersectionObserverConnected(&self, node: u64);
    fn StatefulFormControlConnected(&self, node: u64);
    fn FormStateFinishedParsing(&self, node: u64, kind: FormStateParsingKind, was_finished: bool);
    fn FormStateDocumentFinishedParsing(&self);
    fn AttributeChanged(&self, change: AttributeChange);
    /// Synchronous source removal, before the canonical parent link changes.
    fn WillRemove(&self, node: u64);
    fn SetPopoverOpen(
        &self,
        node: u64,
        open: bool,
        source: Option<u64>,
    ) -> Result<(), crate::dom_mutation::DOMMutationError>;
    fn SetDialogModal(
        &self,
        node: u64,
        open: bool,
        return_value: Option<&[u16]>,
    ) -> Result<(), crate::dom_mutation::DOMMutationError>;
    fn InputValueAssigned(&self, node: u64, value: Rc<[u16]>);
    fn InputInitialized(&self, node: u64);
    fn MediaInitialized(&self, node: u64);
    fn MediaFinishedParsing(&self, node: u64);
    fn MediaSourceChanged(&self, media: u64, source: u64, added: bool);
    fn MediaInserted(&self, node: u64);
    fn AnchorInserted(&self, node: u64);
    fn AnchorRemoved(&self, node: u64);
    fn MediaRemoved(&self, node: u64);
    fn MediaAttached(&self, node: u64);
    fn InputAttached(&self, node: u64, layout_image: Option<bool>);
    fn InputFilesAssigned(&self, node: u64, files: Rc<fileapi::FileList>);
    fn InputFilesCleared(&self, node: u64);
    fn DetailsInsertedInto(&self, node: u64);
    fn DialogInsertedInto(&self, node: u64, insertion_point_connected: bool);
    fn SelectTextStyleAndContentChanged(&self, node: u64);
    fn SelectFinishedParsingChildren(&self, node: u64);
    fn SelectSlottedButtonChanged(&self, node: u64);
    fn OptionMutationObserverChanged(&self, node: u64, in_style_recalc: bool);
    fn SelectDidRecalcStyle(&self, node: u64);
    fn SelectMutationObserverChanged(&self, node: u64);
    fn SelectPickerDidRecalcStyle(&self, node: u64);
    fn ElementLayoutDetached(&self, node: u64);
}
/// SelectType's current per-Document lifecycle owner, independent of Script.
pub trait SelectControlLifecycle {
    /// HTMLSelectElement::OptionInserted/Removed, OptGroupInsertedOrRemoved
    /// and HrInsertedOrRemoved. Only a departing option needs its identity.
    fn ListItemsChanged(&self, select: u64, removed_option: Option<u64>);
    fn TextStyleAndContentChanged(&self, select: u64);
    fn FinishedParsingChildren(&self, select: u64);
}
enum LifecycleChange {
    FrameOwnerLoading(crate::frame_owner_loading::FrameOwnerLoadChange),
    VTT(crate::persistent_document::VTTLifecycleChange),
    IntersectionObserverConnected(u64),
    StatefulFormControlConnected(u64),
    FormAssociatedCustomElementUpgraded(u64),
    FormStateFinishedParsing(u64, FormStateParsingKind, bool),
    FormStateDocumentFinishedParsing,
    Attribute(AttributeChange),
    DetailsInsertedInto(u64),
    DialogInsertedInto(u64, bool),
    SelectTextStyleAndContentChanged(u64),
    SelectListItemsChanged(u64, Option<u64>),
    SelectFinishedParsingChildren(u64),
    SelectSlottedButtonChanged(u64),
    OptionMutationObserverChanged(u64, bool),
    SelectDidRecalcStyle(u64),
    SelectMutationObserverChanged(u64),
    SelectPickerDidRecalcStyle(u64),
    ElementLayoutDetached(u64),
    InputValueAssigned(u64, Rc<[u16]>),
    InputInitialized(u64),
    MediaInitialized(u64),
    MediaFinishedParsing(u64),
    MediaSourceChanged(u64, u64, bool),
    MediaInserted(u64),
    AnchorInserted(u64),
    AnchorRemoved(u64),
    MediaRemoved(u64),
    MediaAttached(u64),
    InputAttached(u64, Option<bool>),
    InputFilesAssigned(u64, Rc<fileapi::FileList>),
    InputFilesCleared(u64),
}
/// One `on*` content attribute change of an element: the fact
/// HTMLElement::ParseAttribute (html_element.cc:945-961),
/// HTMLBodyElement::ParseAttribute (html_body_element.cc:116-223) and
/// SVGElement::ParseAttribute (svg_element.cc:508-515) turn into
/// SetAttributeEventListener(event, JSEventHandlerForContentAttribute::
/// Create(context, name, new_value)). The element's EventTargets live in the
/// script bindings, so the DOM records the fact in attribute order and the
/// Window's bindings apply it (the event-name lookup, the body/frameset
/// Window forwarding and the null value's removal) before the target's
/// listeners are next read.
#[derive(Clone, Debug)]
pub struct EventHandlerAttributeChange {
    pub node: u64,
    /// The attribute's local name (`onclick`), the compiled function's name.
    pub name: String,
    /// The new value; `None` when the attribute was removed.
    pub value: Option<SharedUTF16>,
}

/// One HTMLMediaElement / HTMLSourceElement lifecycle fact for the media
/// element's owner in the Window's bindings, in DOM order: the hooks
/// HTMLMediaElement::ParseAttribute(src) (html_media_element.cc:792-810),
/// InsertedInto (:898-926), RemovedFrom (:932-946) and HTMLSourceElement::
/// InsertedInto / RemovedFrom (SourceWasAdded / SourceWasRemoved) run.
/// The DOM records them under its storage borrow; the media element owner
/// drains them before it next reads or changes an element and from its
/// task source.
#[derive(Clone, Debug)]
pub enum MediaLifecycleChange {
    /// A no-namespace `src` attribute changed on `node` (any element; the
    /// owner keeps the media elements'); `present` is false on removal.
    SrcAttributeChanged { node: u64, present: bool },
    /// A media element was inserted (connected or not).
    Inserted(u64),
    /// A media element was removed from its parent.
    Removed(u64),
    /// A `<source>` child was added to (`added`) or removed from `media`.
    SourceChanged { media: u64, source: u64, added: bool },
}

#[derive(Default)]
pub struct AttributeLifecycleQueue {
    select_control: RefCell<Option<Weak<dyn SelectControlLifecycle>>>,
    frame_owner_document: RefCell<Option<Weak<RefCell<crate::DOM>>>>,
    form_controller: RefCell<Option<Weak<dyn crate::form_controller::DocumentFormController>>>,
    owner: RefCell<Option<Weak<dyn AttributeLifecycle>>>,
    pending: RefCell<VecDeque<LifecycleChange>>,
    popup_pending: RefCell<VecDeque<PopupLifecycleChange>>,
    event_handler_pending: RefCell<VecDeque<EventHandlerAttributeChange>>,
    media_disabled: Cell<bool>,
    media_pending: RefCell<VecDeque<MediaLifecycleChange>>,
}
impl AttributeLifecycleQueue {
    /// Preserve pre-binding parser changes for a media owner. A document
    /// without one must not accumulate src mutations (including images).
    pub fn SetMediaLifecycleEnabled(&self, enabled: bool) {
        self.media_disabled.set(!enabled);
        if !enabled {
            self.media_pending.take();
        }
    }

    /// Whether a media lifecycle fact waits for the media element owner.
    pub fn HasMediaLifecycleChanges(&self) -> bool {
        !self.media_pending.borrow().is_empty()
    }
    /// The recorded media lifecycle facts, in DOM order.
    pub fn TakeMediaLifecycleChanges(&self) -> VecDeque<MediaLifecycleChange> {
        std::mem::take(&mut *self.media_pending.borrow_mut())
    }
    fn RecordMedia(&self, change: MediaLifecycleChange) {
        if !self.media_disabled.get() {
            self.media_pending.borrow_mut().push_back(change);
        }
    }
    /// Records an `on*` content attribute change (see
    /// `EventHandlerAttributeChange`). Only no-namespace attributes can name
    /// an event handler (the AttributeTriggers table is keyed by
    /// no-namespace names, html_element.cc:840-843).
    pub fn RecordEventHandlerAttribute(&self, node: u64, name: &str, value: Option<SharedUTF16>) {
        if name.len() > 2 && name.starts_with("on") {
            self.event_handler_pending
                .borrow_mut()
                .push_back(EventHandlerAttributeChange {
                    node,
                    name: name.to_owned(),
                    value,
                });
        }
    }
    pub fn HasEventHandlerAttributeChanges(&self) -> bool {
        !self.event_handler_pending.borrow().is_empty()
    }
    /// The recorded `on*` attribute changes, in attribute-change order.
    pub fn TakeEventHandlerAttributeChanges(&self) -> VecDeque<EventHandlerAttributeChange> {
        std::mem::take(&mut *self.event_handler_pending.borrow_mut())
    }
    pub fn BindSelectControl(&self, owner: Weak<dyn SelectControlLifecycle>) {
        *self.select_control.borrow_mut() = Some(owner);
    }
    fn SelectControl(&self) -> Option<Rc<dyn SelectControlLifecycle>> {
        self.select_control.borrow().as_ref()?.upgrade()
    }
    pub fn BindFormController(
        &self,
        owner: Weak<dyn crate::form_controller::DocumentFormController>,
    ) {
        *self.form_controller.borrow_mut() = Some(owner);
    }
    fn FormController(&self) -> Option<Rc<dyn crate::form_controller::DocumentFormController>> {
        self.form_controller
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
    }
    /// Whether a popover/dialog lifecycle fact is waiting for its owner. Blink
    /// runs those hooks only from the attribute/insertion that produced them.
    pub fn HasPopupLifecycleChanges(&self) -> bool {
        !self.popup_pending.borrow().is_empty()
    }
    pub fn TakePopupLifecycleChanges(&self) -> VecDeque<PopupLifecycleChange> {
        std::mem::take(&mut *self.popup_pending.borrow_mut())
    }
    pub(crate) fn BindFrameOwnerDocument(&self, document: Weak<RefCell<crate::DOM>>) {
        *self.frame_owner_document.borrow_mut() = Some(document);
    }
    pub(crate) fn HasFrameOwnerDocument(&self) -> bool {
        self.frame_owner_document
            .borrow()
            .as_ref()
            .is_some_and(|document| document.strong_count() != 0)
    }
    pub(crate) fn RecordFrameOwnerLoading(
        &self,
        change: crate::frame_owner_loading::FrameOwnerLoadChange,
    ) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::FrameOwnerLoading(change));
    }
    pub(crate) fn RecordVTTLifecycle(
        &self,
        change: crate::persistent_document::VTTLifecycleChange,
    ) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::VTT(change));
    }
    pub fn RecordAnchorInserted(&self, node: u64) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::AnchorInserted(node));
    }
    pub fn RecordAnchorRemoved(&self, node: u64) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::AnchorRemoved(node));
    }
    pub fn RecordIntersectionObserverConnected(&self, node: u64) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::IntersectionObserverConnected(node));
    }

    pub fn HasOwner(&self) -> bool {
        self.owner
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .is_some()
    }
    pub fn Bind(&self, owner: Weak<dyn AttributeLifecycle>) {
        assert!(
            self.owner.borrow().is_none(),
            "one attribute lifecycle owner per document"
        );
        *self.owner.borrow_mut() = Some(owner);
    }
    fn Owner(&self) -> Result<Rc<dyn AttributeLifecycle>, crate::dom_mutation::DOMMutationError> {
        self.owner
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or(crate::error::DOMException {
                kind: crate::error::DOMExceptionKind::LogicError,
                message: "popup methods require the canonical native element lifecycle owner",
            })
    }
    pub(crate) fn SetPopoverOpen(
        &self,
        node: u64,
        open: bool,
        source: Option<u64>,
    ) -> Result<(), crate::dom_mutation::DOMMutationError> {
        self.Owner()?.SetPopoverOpen(node, open, source)
    }
    pub(crate) fn SetDialogModal(
        &self,
        node: u64,
        open: bool,
        return_value: Option<&[u16]>,
    ) -> Result<(), crate::dom_mutation::DOMMutationError> {
        self.Owner()?.SetDialogModal(node, open, return_value)
    }
    pub(crate) fn WillRemove(&self, node: u64) {
        // ChildFrameDisconnector runs before the owner's removal callbacks.
        // Borrow just this original frame alias; never hold DOM across detach.
        let frame = self
            .frame_owner_document
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .and_then(|document| {
                let owner = document.borrow();
                let doc = owner.GetDocument();
                doc.FindNodeById(node)
                    .and_then(|index| doc.ContentFrame(index))
            });
        if let Some(frame) = frame {
            frame.DetachForRemove();
        }
        self.popup_pending
            .borrow_mut()
            .push_back(PopupLifecycleChange::Removed(node));
        let owner = self.owner.borrow().as_ref().and_then(Weak::upgrade);
        if let Some(owner) = owner {
            owner.WillRemove(node);
        }
    }
    pub fn Record(&self, change: AttributeChange) {
        // Element::AttributeChanged -> ParseAttribute for every reason
        // (directly, by the parser, by cloning): an event handler content
        // attribute's listener follows its value.
        if change.namespace.is_empty() {
            self.RecordEventHandlerAttribute(
                change.node,
                &change.name,
                change.new_value_utf16.clone().or_else(|| {
                    change
                        .new_value
                        .as_ref()
                        .map(|value| ShareUTF16(&value.encode_utf16().collect::<Vec<_>>(), &Default::default()))
                }),
            );
        }
        // HTMLMediaElement::ParseAttribute(src) for every reason.
        if change.namespace.is_empty() && change.name == "src" {
            self.RecordMedia(MediaLifecycleChange::SrcAttributeChanged {
                node: change.node,
                present: change.new_value.is_some() || change.new_value_utf16.is_some(),
            });
        }
        if change.namespace.is_empty()
            && matches!(
                change.name.as_str(),
                "popover" | "open" | "closedby" | "interestfor"
            )
        {
            self.popup_pending
                .borrow_mut()
                .push_back(PopupLifecycleChange::Attribute(change.clone()));
        }
        if self
            .owner
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .is_some()
        {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::Attribute(change));
        }
    }
    /// HTMLDetailsElement::InsertedInto follows the canonical DOM insertion
    /// stage and shares its synchronous transaction order with attributes.
    // Dialog rare-data construction may precede native lifecycle binding.
    // Retain the source insertion identity, as InputInitialized does.
    pub fn RecordDialogInsertedInto(&self, node: u64, insertion_point_connected: bool) {
        self.popup_pending
            .borrow_mut()
            .push_back(PopupLifecycleChange::DialogInserted(
                node,
                insertion_point_connected,
            ));
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::DialogInsertedInto(
                node,
                insertion_point_connected,
            ));
    }
    pub fn RecordDetailsInsertedInto(&self, node: u64) {
        if self.HasOwner() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::DetailsInsertedInto(node));
        }
    }
    pub fn RecordSelectTextStyleAndContentChanged(&self, node: u64) {
        if self.HasOwner() || self.SelectControl().is_some() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::SelectTextStyleAndContentChanged(node));
        }
    }
    pub(crate) fn RecordSelectListItemsChanged(&self, select: u64, removed_option: Option<u64>) {
        if self.SelectControl().is_none() {
            return;
        }
        let mut pending = self.pending.borrow_mut();
        // A run of parser insertions invalidates one selection snapshot.
        if removed_option.is_none()
            && matches!(pending.back(), Some(LifecycleChange::SelectListItemsChanged(id, None)) if *id == select)
        {
            return;
        }
        pending.push_back(LifecycleChange::SelectListItemsChanged(
            select,
            removed_option,
        ));
    }
    pub fn RecordSelectFinishedParsingChildren(&self, node: u64) {
        if self.HasOwner() || self.SelectControl().is_some() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::SelectFinishedParsingChildren(node));
        }
    }
    pub fn RecordSelectSlottedButtonChanged(&self, node: u64) {
        if self.HasOwner() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::SelectSlottedButtonChanged(node));
        }
    }
    pub fn RecordStatefulFormControlConnected(&self, node: u64) {
        if self.HasOwner() || self.FormController().is_some() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::StatefulFormControlConnected(node));
        }
    }
    pub fn RecordFormAssociatedCustomElementUpgraded(&self, node: u64) {
        if self.FormController().is_some() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::FormAssociatedCustomElementUpgraded(node));
        }
    }
    pub fn RecordFormStateFinishedParsing(
        &self,
        node: u64,
        kind: FormStateParsingKind,
        was_finished: bool,
    ) {
        if self.HasOwner() || self.FormController().is_some() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::FormStateFinishedParsing(
                    node,
                    kind,
                    was_finished,
                ));
        }
    }
    pub fn RecordFormStateDocumentFinishedParsing(&self) {
        if self.HasOwner() || self.FormController().is_some() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::FormStateDocumentFinishedParsing);
        }
    }
    pub fn RecordOptionMutationObserverChanged(&self, node: u64, in_style_recalc: bool) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::OptionMutationObserverChanged(
                node,
                in_style_recalc,
            ));
    }
    pub fn RecordSelectDidRecalcStyle(&self, node: u64) {
        if self.HasOwner() || self.SelectControl().is_some() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::SelectDidRecalcStyle(node));
        }
    }
    pub fn RecordSelectMutationObserverChanged(&self, node: u64) {
        if self.HasOwner() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::SelectMutationObserverChanged(node));
        }
    }
    pub fn RecordSelectPickerDidRecalcStyle(&self, node: u64) {
        if self.HasOwner() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::SelectPickerDidRecalcStyle(node));
        }
    }
    pub fn RecordElementLayoutDetached(&self, node: u64) {
        if self.HasOwner() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::ElementLayoutDetached(node));
        }
    }
    // Source: HTMLInputElement constructor / ParserDidSetAttributes ->
    // InitializeTypeInParsing. Keep initial allocations until the native
    // lifecycle owner is bound; no observer runs under the Document borrow.
    pub fn RecordInputValueAssigned(&self, node: u64, value: Rc<[u16]>) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::InputValueAssigned(node, value));
    }
    pub fn RecordInputInitialized(&self, node: u64) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::InputInitialized(node));
    }
    pub fn RecordMediaSourceChanged(&self, media: u64, source: u64, added: bool) {
        self.RecordMedia(MediaLifecycleChange::SourceChanged { media, source, added });
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::MediaSourceChanged(media, source, added));
    }
    pub fn RecordMediaRemoved(&self, node: u64) {
        self.RecordMedia(MediaLifecycleChange::Removed(node));
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::MediaRemoved(node));
    }
    pub fn RecordMediaInserted(&self, node: u64) {
        self.RecordMedia(MediaLifecycleChange::Inserted(node));
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::MediaInserted(node));
    }
    pub fn RecordMediaAttached(&self, node: u64) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::MediaAttached(node));
    }
    pub fn RecordMediaFinishedParsing(&self, node: u64) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::MediaFinishedParsing(node));
    }
    pub fn RecordMediaInitialized(&self, node: u64) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::MediaInitialized(node));
    }
    pub fn RecordInputAttached(&self, node: u64, layout_image: Option<bool>) {
        if self.HasOwner() {
            self.pending
                .borrow_mut()
                .push_back(LifecycleChange::InputAttached(node, layout_image));
        }
    }
    pub fn RecordInputFilesAssigned(&self, node: u64, files: Rc<fileapi::FileList>) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::InputFilesAssigned(node, files));
    }
    pub fn RecordInputFilesCleared(&self, node: u64) {
        self.pending
            .borrow_mut()
            .push_back(LifecycleChange::InputFilesCleared(node));
    }
    pub fn Drain(&self) {
        if !self.HasOwner()
            && !self.HasFrameOwnerDocument()
            && self.FormController().is_none()
            && self.SelectControl().is_none()
        {
            return;
        }
        // Each queued fact is moved out before invoking its class owner.
        // Nested setters must finish their own source lifecycle before the
        // listener returns (e.g. beforetoggle's state revalidation).
        // Move this call's existing facts into its own continuation. A nested
        // setter drains newly recorded facts before this continuation resumes,
        // rather than consuming older sibling facts from the outer batch.
        let mut continuation = std::mem::take(&mut *self.pending.borrow_mut());
        while let Some(change) = continuation.pop_front() {
            let change = match change {
                LifecycleChange::FrameOwnerLoading(change) => {
                    let document = self
                        .frame_owner_document
                        .borrow()
                        .as_ref()
                        .and_then(Weak::upgrade);
                    if let Some(document) = document {
                        crate::frame_owner_loading::DispatchFrameOwnerLoadChange(&document, change);
                    }
                    if !self.pending.borrow().is_empty() {
                        self.Drain();
                    }
                    continue;
                }
                change => change,
            };
            if let LifecycleChange::VTT(change) = &change {
                change.Dispatch();
                if !self.pending.borrow().is_empty() {
                    self.Drain();
                }
                continue;
            }
            if let Some(controller) = self.FormController() {
                match &change {
                    LifecycleChange::StatefulFormControlConnected(node) => {
                        controller.StatefulControlConnected(*node)
                    }
                    LifecycleChange::FormAssociatedCustomElementUpgraded(node) => {
                        controller.CustomElementUpgraded(*node)
                    }
                    LifecycleChange::FormStateFinishedParsing(node, kind, was_finished) => {
                        controller.FinishedParsing(*node, *kind, *was_finished)
                    }
                    LifecycleChange::FormStateDocumentFinishedParsing => {
                        controller.DocumentFinishedParsing()
                    }
                    _ => {}
                }
            }
            if let Some(select) = self.SelectControl() {
                let handled = match &change {
                    LifecycleChange::SelectTextStyleAndContentChanged(node)
                    | LifecycleChange::SelectDidRecalcStyle(node) => {
                        select.TextStyleAndContentChanged(*node);
                        true
                    }
                    LifecycleChange::SelectListItemsChanged(node, removed) => {
                        select.ListItemsChanged(*node, *removed);
                        true
                    }
                    LifecycleChange::SelectFinishedParsingChildren(node) => {
                        select.FinishedParsingChildren(*node);
                        true
                    }
                    _ => false,
                };
                if handled {
                    if !self.pending.borrow().is_empty() {
                        self.Drain();
                    }
                    continue;
                }
            }
            let owner = self.owner.borrow().as_ref().and_then(Weak::upgrade);
            if let Some(owner) = owner {
                match change {
                    LifecycleChange::FrameOwnerLoading(_) => {
                        unreachable!("native frame loading dispatched above")
                    }
                    LifecycleChange::VTT(_) => {
                        unreachable!("native VTT lifecycle dispatched above")
                    }
                    LifecycleChange::InputValueAssigned(node, value) => {
                        owner.InputValueAssigned(node, value)
                    }
                    LifecycleChange::InputInitialized(node) => owner.InputInitialized(node),
                    LifecycleChange::MediaInitialized(node) => owner.MediaInitialized(node),
                    LifecycleChange::MediaFinishedParsing(node) => owner.MediaFinishedParsing(node),
                    LifecycleChange::MediaSourceChanged(media, source, added) => {
                        owner.MediaSourceChanged(media, source, added)
                    }
                    LifecycleChange::MediaInserted(node) => owner.MediaInserted(node),
                    LifecycleChange::AnchorInserted(node) => owner.AnchorInserted(node),
                    LifecycleChange::AnchorRemoved(node) => owner.AnchorRemoved(node),
                    LifecycleChange::IntersectionObserverConnected(node) => {
                        owner.IntersectionObserverConnected(node)
                    }
                    LifecycleChange::MediaRemoved(node) => owner.MediaRemoved(node),
                    LifecycleChange::MediaAttached(node) => owner.MediaAttached(node),
                    LifecycleChange::InputAttached(node, layout_image) => {
                        owner.InputAttached(node, layout_image)
                    }
                    LifecycleChange::InputFilesAssigned(node, files) => {
                        owner.InputFilesAssigned(node, files)
                    }
                    LifecycleChange::StatefulFormControlConnected(node) => {
                        owner.StatefulFormControlConnected(node)
                    }
                    LifecycleChange::FormAssociatedCustomElementUpgraded(_) => {}
                    LifecycleChange::FormStateFinishedParsing(node, kind, finished) => {
                        owner.FormStateFinishedParsing(node, kind, finished)
                    }
                    LifecycleChange::FormStateDocumentFinishedParsing => {
                        owner.FormStateDocumentFinishedParsing()
                    }
                    LifecycleChange::InputFilesCleared(node) => owner.InputFilesCleared(node),
                    LifecycleChange::Attribute(change) => owner.AttributeChanged(change),
                    LifecycleChange::DetailsInsertedInto(node) => owner.DetailsInsertedInto(node),
                    LifecycleChange::DialogInsertedInto(node, connected) => {
                        owner.DialogInsertedInto(node, connected)
                    }
                    LifecycleChange::SelectTextStyleAndContentChanged(node) => {
                        owner.SelectTextStyleAndContentChanged(node)
                    }
                    // The selection snapshot belongs exclusively to SelectType.
                    LifecycleChange::SelectListItemsChanged(..) => {}
                    LifecycleChange::SelectFinishedParsingChildren(node) => {
                        owner.SelectFinishedParsingChildren(node)
                    }
                    LifecycleChange::SelectSlottedButtonChanged(node) => {
                        owner.SelectSlottedButtonChanged(node)
                    }
                    LifecycleChange::OptionMutationObserverChanged(node, recalc) => {
                        owner.OptionMutationObserverChanged(node, recalc)
                    }
                    LifecycleChange::SelectDidRecalcStyle(node) => owner.SelectDidRecalcStyle(node),
                    LifecycleChange::SelectMutationObserverChanged(node) => {
                        owner.SelectMutationObserverChanged(node)
                    }
                    LifecycleChange::SelectPickerDidRecalcStyle(node) => {
                        owner.SelectPickerDidRecalcStyle(node)
                    }
                    LifecycleChange::ElementLayoutDetached(node) => {
                        owner.ElementLayoutDetached(node)
                    }
                }
            }
            if !self.pending.borrow().is_empty() {
                self.Drain();
            }
        }
    }
}
/// Clone the queue under the DOM borrow, then release it before source class
/// callbacks can synchronously read or mutate that same DOM owner. Nested
/// mutations drain their own facts synchronously after releasing their DOM borrow.
pub fn DrainAttributeLifecycle(document: &Rc<RefCell<crate::DOM>>) {
    let queue = document.borrow().GetDocument().AttributeLifecycle().clone();
    queue.Drain();
    // Source frame-owner loading may call the native CreateFrame client and
    // reenter DOM. Preserve the same released-borrow transaction boundary.
    // A required port is retained on Document, together with its pending
    // notification/request, rather than published as a successful no-frame.
    let _ = crate::frame_owner_loading::DrainBoundFrameOwnerLoading(document);
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Owner {
        queue: Rc<AttributeLifecycleQueue>,
        seen: RefCell<Vec<String>>,
    }
    impl AttributeLifecycle for Owner {
        fn AnchorInserted(&self, _node: u64) {}
        fn AnchorRemoved(&self, _node: u64) {}
        fn IntersectionObserverConnected(&self, _: u64) {}
        fn MediaRemoved(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }

        fn MediaSourceChanged(&self, _: u64, _: u64, _: bool) {
            unreachable!("attribute-only fixture")
        }

        fn StatefulFormControlConnected(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn FormStateFinishedParsing(&self, _: u64, _: FormStateParsingKind, _: bool) {
            unreachable!("attribute-only fixture")
        }
        fn FormStateDocumentFinishedParsing(&self) {
            unreachable!("attribute-only fixture")
        }
        fn MediaInserted(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn MediaAttached(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn MediaFinishedParsing(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn MediaInitialized(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn SelectPickerDidRecalcStyle(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn SelectMutationObserverChanged(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn ElementLayoutDetached(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn SelectDidRecalcStyle(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn OptionMutationObserverChanged(&self, _: u64, _: bool) {
            unreachable!("attribute-only fixture")
        }
        fn SelectTextStyleAndContentChanged(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }

        fn SelectFinishedParsingChildren(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }
        fn SelectSlottedButtonChanged(&self, _: u64) {
            unreachable!("attribute-only fixture")
        }

        fn SetPopoverOpen(
            &self,
            _: u64,
            _: bool,
            _: Option<u64>,
        ) -> Result<(), crate::dom_mutation::DOMMutationError> {
            unreachable!("attribute-only fixture");
        }
        fn SetDialogModal(
            &self,
            _: u64,
            _: bool,
            _: Option<&[u16]>,
        ) -> Result<(), crate::dom_mutation::DOMMutationError> {
            unreachable!("attribute-only fixture");
        }
        fn WillRemove(&self, _node: u64) {
            unreachable!("attribute-only fixture");
        }
        fn InputValueAssigned(&self, _node: u64, _value: Rc<[u16]>) {
            unreachable!("attribute-only fixture");
        }
        fn InputInitialized(&self, _node: u64) {
            unreachable!("attribute-only fixture");
        }
        fn InputAttached(&self, _node: u64, _layout_image: Option<bool>) {
            unreachable!("attribute-only fixture");
        }
        fn InputFilesAssigned(&self, _node: u64, _files: Rc<fileapi::FileList>) {
            unreachable!("attribute-only fixture");
        }
        fn InputFilesCleared(&self, _node: u64) {
            unreachable!("attribute-only fixture");
        }
        fn DialogInsertedInto(&self, _node: u64, _connected: bool) {
            unreachable!("attribute-only fixture");
        }
        fn DetailsInsertedInto(&self, _node: u64) {
            unreachable!("attribute-only fixture");
        }
        fn AttributeChanged(&self, change: AttributeChange) {
            self.seen.borrow_mut().push(change.name.clone());
            if change.name == "open" {
                self.queue.Record(change_named("type"));
                // Source setter lifecycle completes before this listener
                // returns to the outer owner's beforetoggle revalidation.
                self.queue.Drain();
                assert_eq!(&*self.seen.borrow(), &["open", "type"]);
            }
        }
    }
    fn change_named(name: &str) -> AttributeChange {
        AttributeChange {
            node: 9,
            name: name.into(),
            namespace: String::new(),
            old_value: None,
            new_value: Some(String::new()),
            old_value_utf16: None,
            new_value_utf16: Some(ShareUTF16(&[], &Default::default())),
            reason: AttributeModificationReason::Directly,
            was_connected: false,
        }
    }
    #[test]
    fn nested_attribute_callbacks_finish_before_outer_continuation() {
        let queue = Rc::new(AttributeLifecycleQueue::default());
        let owner = Rc::new(Owner {
            queue: queue.clone(),
            seen: RefCell::new(Vec::new()),
        });
        let source: Rc<dyn AttributeLifecycle> = owner.clone();
        queue.Bind(Rc::downgrade(&source));
        queue.Record(change_named("open"));
        queue.Record(change_named("name"));
        queue.Drain();
        assert_eq!(&*owner.seen.borrow(), &["open", "type", "name"]);
        queue.Drain();
        assert_eq!(owner.seen.borrow().len(), 3);
    }
}
