//! The DefaultActionsUnit's form owners over the live DOM owner (moved from
//! the facade's `page_input_type`; C6b): form submission, reset, implicit
//! submission, entry lists and control state, and the `<select>` default
//! actions over the retained list-box / type-ahead owners.
//!
//! The InputTypes themselves are the translated classes in
//! `core/html/forms` (InputType::CreateView, HTMLInputElement); this module
//! keeps only the form-side ports those classes and the Page call.

use interaction_output::core::editing::editing_behavior::InteractionTextSettings;
use super::default_event::DefaultEvent;
use interaction_event_dispatch::core::dom::events::{
    event::{Event as NativeEvent, EventInit, EventRef},
    event_dispatch_result::DispatchEventResult as NativeDispatchEventResult,
};
use interaction_event_dispatch::core::events::submit_event::{SubmitEvent, SubmitEventInit};
use super::{
    Attribute, HasAttribute, InputTypeContext, InteractionDocument, IsElement, ReadNode,
};
use dom::dom_mutation::{DOMMutation, DOMMutationType};
pub use crate::core::html::forms::html_form_element::RequestSubmitError;
use crate::core::html::forms::{
    html_form_element::{
        FormResetState, FormSubmissionState, HTMLFormElement,
    },
    html_input_element::ResetInputElement,
    html_select_element::HTMLSelectElement,
    html_text_area_element::HTMLTextAreaElement,
    input_type::{
        TextControlSetValueSelection, Type as SourceInputType, ValueMode, ValueModeForType,
    },
    menu_list_popup::MenuListPopup,
    select_type::{ListBoxSelectionState, SelectEvent},
    type_ahead::{TypeAhead, TypeAheadDataSource},
};
use crate::core::html::parser::html_parser_idioms::NumberTypeParser as HTMLNumberParser;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
/// The select controls' frame: its identity, the frame tree's FrameHost and
/// the Document (root node) the controls belong to.
#[derive(Clone)]
struct SelectFrame {
    frame: interaction_hit_testing::frame::InteractionFrameId,
    host: Rc<dyn interaction_hit_testing::frame::FrameHost>,
    document: dom::Node,
}
/// Only native source default-action state and element owners are retained
/// here, keyed by canonical identities. No DOM tree, control value, fragment
/// geometry or selection is copied into these maps.
pub struct DefaultActionState {
    pub input_preferences: std::cell::Cell<interaction_input::host::input_preferences::InputPreferences>,
    anchors: RefCell<
        HashMap<
            dom::Node,
            Rc<crate::core::html::html_anchor_element::HTMLAnchorElementBase>,
        >,
    >,
    select_host: RefCell<Option<Rc<dyn super::select_control::SelectControlHost>>>,
    /// The Document's SelectType lifecycle owner (the attribute lifecycle
    /// holds it weakly).
    select_lifecycle: RefCell<Option<Rc<dyn dom::attribute_lifecycle::SelectControlLifecycle>>>,
    /// The select controls' Document's frame (its root node), read through
    /// the frame tree's FrameHost for the LayoutObject facts SelectType reads.
    select_frame: RefCell<Option<SelectFrame>>,
    pub numbers: HTMLNumberParser,
    pub validation: super::form_validation::FormValidationState,
    form_resets: RefCell<foundation::IdMap<u64, Rc<FormResetState>>>,
    forms: RefCell<HashMap<dom::Node, Rc<FormSubmissionState>>>,
    selects: RefCell<foundation::IdMap<u64, RetainedSelectState>>,
    form_controls: RefCell<
        HashMap<dom::Node, Rc<RetainedFormControlSubmission>>,
    >,
    labels: RefCell<
        HashMap<
            u64,
            Rc<crate::core::html::forms::html_label_element::LabelDefaultState>,
        >,
    >,
    /// Each SpinButtonElement's own members (spin_button_element.h:97-102),
    /// keyed by the spin button's node id.
    spin_buttons: RefCell<
        foundation::IdMap<u64, crate::core::html::forms::spin_button_element::SpinButtonState>,
    >,
    /// TextFieldInputType::has_registered_wheel_event_handler_
    /// (text_field_input_type.h), keyed by the input's node id.
    registered_wheel_event_handlers: RefCell<std::collections::HashSet<u64>>,
}
#[derive(Default)]
pub(crate) struct RetainedFormControlSubmission {
    pub(crate) activated: Rc<Cell<bool>>,
    pub(crate) image_point: Cell<(i32, i32)>,
}
// HTMLSelectElement owns TypeAhead across SelectType changes. Only the
// subtype's original list-box state is replaced when rendering type changes.
struct RetainedSelectState {
    menu: bool,
    listbox: Rc<ListBoxSelectionState>,
    type_ahead: Rc<TypeAhead>,
    menu_active_option:
        Rc<crate::core::html::forms::select_type::MenuListActiveOptionState>,
}
impl Default for DefaultActionState {
    fn default() -> Self {
        let numbers = HTMLNumberParser::FromDoubleConversion(Rc::new(
            foundation::number_conversion::double_conversion::ChromiumDoubleConversion,
        ));
        Self {
            input_preferences: Default::default(),
            anchors: RefCell::new(HashMap::new()),
            select_host: RefCell::new(None),
            select_lifecycle: RefCell::new(None),
            select_frame: RefCell::new(None),
            validation: super::form_validation::FormValidationState::new(numbers.clone()),
            numbers,
            labels: RefCell::new(HashMap::new()),
            selects: RefCell::new(foundation::IdMap::new()),
            form_controls: RefCell::new(HashMap::new()),
            form_resets: RefCell::new(foundation::IdMap::new()),
            forms: RefCell::new(HashMap::new()),
            spin_buttons: RefCell::new(foundation::IdMap::new()),
            registered_wheel_event_handlers: RefCell::new(std::collections::HashSet::new()),
        }
    }
}
impl DefaultActionState {
    /// The members of the SpinButtonElement `spin` (its constructor's
    /// initial values on first use, spin_button_element.cc:46-59).
    pub(crate) fn SpinButton<R>(
        &self,
        spin: u64,
        f: impl FnOnce(&mut crate::core::html::forms::spin_button_element::SpinButtonState) -> R,
    ) -> R {
        f(self.spin_buttons.borrow_mut().entry(spin).or_default())
    }
    /// TextFieldInputType::has_registered_wheel_event_handler_ of `input`.
    pub(crate) fn HasRegisteredWheelEventHandler(&self, input: u64) -> bool {
        self.registered_wheel_event_handlers.borrow().contains(&input)
    }
    pub(crate) fn SetRegisteredWheelEventHandler(&self, input: u64, registered: bool) {
        let mut set = self.registered_wheel_event_handlers.borrow_mut();
        if registered {
            set.insert(input);
        } else {
            set.remove(&input);
        }
    }
}
impl DefaultActionState {
    pub(super) fn TypeAheadSettings(&self) -> Option<InteractionTextSettings> {
        self.select_host.borrow().as_ref()?.TextSettings()
    }

    pub fn Anchor(
        &self,
        owner: dom::Node,
        create: impl FnOnce() -> Rc<
            crate::core::html::html_anchor_element::HTMLAnchorElementBase,
        >,
    ) -> Rc<crate::core::html::html_anchor_element::HTMLAnchorElementBase> {
        self.anchors
            .borrow_mut()
            .entry(owner)
            .or_insert_with(create)
            .clone()
    }
    /// Binds the Document's select controls: their frame services, the
    /// Document's SelectType lifecycle owner (kept here; the Document's
    /// attribute lifecycle holds it weakly) and the frame view they read.
    pub fn SetSelectControlHost(
        &self,
        document: &InteractionDocument,
        host: Rc<dyn super::select_control::SelectControlHost>,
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
    fn Select(&self, id: u64, menu: bool) -> (Rc<ListBoxSelectionState>, Rc<TypeAhead>) {
        let mut owners = self.selects.borrow_mut();
        let entry = owners.entry(id).or_insert_with(|| RetainedSelectState {
            menu,
            listbox: Rc::new(ListBoxSelectionState::default()),
            type_ahead: Rc::new(TypeAhead::new()),
            menu_active_option: Rc::new(Default::default()),
        });
        if entry.menu != menu {
            entry.menu = menu;
            entry.listbox = Rc::new(ListBoxSelectionState::default());
            entry.menu_active_option = Rc::new(Default::default());
        }
        (entry.listbox.clone(), entry.type_ahead.clone())
    }
    // Source HTMLSelectElement::DispatchBlurEvent, cc:1159. Drop the map
    // borrow before the focus transaction proceeds into author callbacks.
    pub fn ResetSelectTypeAheadForBlur(&self, id: u64) {
        let session = self.selects.borrow().get(&id).map(|s| s.type_ahead.clone());
        if let Some(session) = session {
            session.ResetSession();
        }
    }
    /// MenuListSelectType::DidBlur's popup half (select_type.cc:968-973):
    /// a visible native popup hides (HidePopup → PopupMenu::Hide →
    /// ChromeClient::ClosePagePopup, whose DidClosePopup runs PopupDidHide).
    /// The blur's change dispatch stays with the focus transaction.
    pub fn HideNativeSelectPopupForBlur(&self, document: &InteractionDocument, id: u64) {
        let visible = ReadNode(document, id, |d, node, index| {
            node.IsHTMLElement("select") && d.SelectNativePopupIsVisible(index)
        })
        .unwrap_or(false);
        if !visible {
            return;
        }
        let identity = document.borrow().GetDocument().RootHandle().Identity();
        let host = self.select_host.borrow().clone();
        if let Some(host) = host {
            host.ClosePopupMenu(identity, id);
        }
        SetNativeSelectPopupIsVisible(document, id, false);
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
        Some(interaction_output::core::page::popup_menu::PopupMenuAnchor {
            x: f64::from(rect.x()) / zoom,
            y: f64::from(rect.y()) / zoom,
            width: f64::from(rect.width()) / zoom,
            height: f64::from(rect.height()) / zoom,
        })
    }

    fn FormSubmission(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<Rc<FormSubmissionState>> {
        let identity = ReadNode(document, id, |document, node, index| {
            IsElement(node, "form").then(|| document.NodeHandle(index))
        })
        .flatten()?;
        Some(self.forms.borrow_mut().entry(identity).or_default().clone())
    }
    pub(crate) fn FormControl(
        &self,
        document: &InteractionDocument,
        id: u64,
    ) -> Option<Rc<RetainedFormControlSubmission>> {
        let identity = ReadNode(document, id, |document, _, index| {
            document.NodeHandle(index)
        })?;
        Some(
            self.form_controls
                .borrow_mut()
                .entry(identity)
                .or_default()
                .clone(),
        )
    }
    fn FormReset(&self, id: u64) -> Rc<FormResetState> {
        self.form_resets.borrow_mut().entry(id).or_default().clone()
    }
    pub fn Label(
        &self,
        id: u64,
    ) -> Rc<crate::core::html::forms::html_label_element::LabelDefaultState> {
        self.labels.borrow_mut().entry(id).or_default().clone()
    }
    /// Document::ExistingAXObjectCache() is present (a turn borrow of the
    /// SelectControlHost).
    pub fn HasExistingAXObjectCache(&self) -> bool {
        let host = self.select_host.borrow().clone();
        host.is_some_and(|host| host.HasExistingAXObjectCache())
    }
}

fn AttributeValue(c: &InputTypeContext<'_>, id: u64, name: &str) -> String {
    Attribute(&c.document, id, name)
}
/// The Blink class HTMLElementFactory constructed element `id` as
/// (`HTMLElementClass`); control behaviour is chosen by it, not by tag strings.
pub fn ElementClass(
    c: &InputTypeContext<'_>,
    id: u64,
) -> crate::core::html::html_element_class::HTMLElementClass {
    use crate::core::html::html_element_class::HTMLElementClass;
    ReadNode(&c.document, id, |_, n, _| {
        if n.Type() == dom::persistent_document::DOMNodeType::kElement
            && n.Namespace() == dom::persistent_document::DOMNamespace::kHTML
        {
            HTMLElementClass::ForHTMLLocalName(n.Name())
        } else {
            HTMLElementClass::Other
        }
    })
    .unwrap_or(HTMLElementClass::Other)
}
// cpp: interaction/input_type.cc:66-90
fn FormOwner(c: &InputTypeContext<'_>, id: u64) -> Option<u64> {
    ReadNode(&c.document, id, |document, _, index| {
        document
            .FormOwner(index)
            .map(|index| document.Node(index).Id())
    })
    .flatten()
}
fn SetUserEdited(c: &InputTypeContext<'_>, id: u64) {
    (c.emit_mutation)(&DOMMutation {
        mutation_type: DOMMutationType::kSetControlUserEdited,
        target_node_id: id,
        bool_value: true,
        ..Default::default()
    });
}
fn SetChecked(c: &InputTypeContext<'_>, id: u64, checked: bool) {
    (c.emit_mutation)(&DOMMutation {
        mutation_type: DOMMutationType::kSetControlChecked,
        target_node_id: id,
        bool_value: checked,
        ..Default::default()
    })
}
fn Checked(c: &InputTypeContext<'_>, id: u64) -> bool {
    ReadNode(&c.document, id, |d, _, i| d.ControlChecked(i)).unwrap_or(false)
}
/// HTMLFormElement::reset() over the form's retained reset state.
pub fn ResetForm(form: u64, c: &InputTypeContext<'_>) {
    let state = c.default_action_state.FormReset(form);
    HTMLFormElement::ResetWithOperations(&state, &PageFormReset { c, form });
}
/// requestSubmit's source admission, shared with the native HTMLFormElement.
/// The subsequent preparation bridge retains the same form transaction state.
pub fn RequestSubmit(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
) -> Result<(), RequestSubmitError> {
    HTMLFormElement::RequestSubmitWithOperations(submitter, &PageRequestSubmit { c, form })
}
pub(crate) struct PageRequestSubmit<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    form: u64,
}
impl PageRequestSubmit<'_, '_> {
    pub(crate) fn IsNativeFormControl(&self, control: &u64) -> bool {
        ReadNode(&self.c.document, *control, |document, _, index| {
            document.IsFormControlElement(index)
        })
        .unwrap_or(false)
    }
    pub(crate) fn CanBeSuccessfulSubmitButton(&self, control: &u64) -> bool {
        use crate::core::html::forms::html_button_element::HTMLButtonElement;
        ReadNode(&self.c.document, *control, |document, node, index| {
            if IsElement(node, "button") {
                let kind = HTMLButtonElement::TypeForAttributes(
                    node.FindAttribute("type")
                        .map_or("", |attribute| attribute.value.as_str()),
                    node.FindAttribute("command").is_some(),
                );
                let owner_select = node.Parent().is_some_and(|parent| {
                    IsElement(document.Node(parent), "select")
                        && document.SelectSlottedButton(parent) == Some(index)
                });
                HTMLButtonElement::CanBeSuccessfulSubmitButtonWithFacts(kind, owner_select)
            } else {
                document.CanBeSuccessfulSubmitButton(index)
            }
        })
        .unwrap_or(false)
    }
    pub(crate) fn IsOwnedByForm(&self, control: &u64) -> bool {
        FormOwner(self.c, *control) == Some(self.form)
    }
    pub(crate) fn PrepareForSubmission(&self, submitter: Option<u64>) {
        SubmitForm(self.c, self.form, submitter, true);
    }
}
// The shared HTMLFormElement owns submission/entry-list reentry admission and
// scope lifetimes. The legacy Page callback still needs the external frame,
// validation and navigation inputs documented below; it is not a substitute
// for source CreateSubmission/target scheduling.
pub fn SubmitForm(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
    dispatch_event: bool,
) {
    let Some(state) = c.default_action_state.FormSubmission(&c.document, form) else {
        return;
    };
    // Source PrepareForSubmission cc:638-640. Script form.submit() bypasses
    // only preparation; it must still obey ScheduleFormSubmission admission.
    if dispatch_event && state.PreparationIsBlocked() {
        return;
    }
    if !ReadNode(&c.document, form, |document, _, index| {
        document.IsActive() && document.IsConnectedToDocument(index)
    })
    .unwrap_or(false)
    {
        return;
    }
    if dispatch_event {
        if ReadNode(&c.document, form, |document, _, _| {
            document
                .SecurityContext()
                .IsSandboxed(weborigin::security::SandboxFlags::FORMS)
        })
        .unwrap_or(true)
        {
            return;
        }
        HTMLFormElement::ExposeUserValidityWithOperations(&PageFormUserValidity { c, form });
        let not_canceled = {
            // Source cc:700-817: restore the event-handler flag before the
            // ScheduleFormSubmission call, including canceled-event/reentry.
            let _scope = state.EnterSubmitEvent();
            let skip_validation = HasAttribute(&c.document, form, "novalidate")
                || submitter.is_some_and(|submitter| {
                    HasAttribute(&c.document, submitter, "formnovalidate")
                });
            if !skip_validation {
                match super::form_validation::ValidateFormInteractively(c, form) {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(error) => {
                        if let Some(callback) = &c.submit_form {
                            callback(Err(FormDataAdmission::NeedsValidation(error)));
                        }
                        return;
                    }
                }
            }
            // Source html_form_element.cc PrepareForSubmission: a bubbling,
            // cancelable SubmitEvent naming the submitter; any result other
            // than kNotCanceled stops the submission.
            let init = SubmitEventInit {
                event_init: EventInit {
                    bubbles: true,
                    cancelable: true,
                    composed: false,
                },
                submitter: submitter.and_then(|submitter| c.event_targets.ResolveTarget(submitter)),
            };
            let submit = EventRef::new(SubmitEvent::Create("submit", &init, c.clock.as_ref()));
            c.DispatchEvent(form, submit) == NativeDispatchEventResult::kNotCanceled
        };
        if !not_canceled {
            return;
        }
    }
    // Source cc:901-912: a formdata listener cannot submit this form while
    // its same retained ConstructEntryList owner is still active.
    if state.SchedulingIsBlocked() {
        return;
    }
    // Source cc:915-916: release is_submitting before flushing dialog events.
    let _dialog_scope = c.host.BeginEventQueueScope();
    let submit_scope = state.EnterOwnedSubmission();
    let task_token = state.BeginScheduledSubmission();
    // FormSubmission::Create cc:262-272: dialog returns before entry-list
    // construction, so neither formdata nor URL/body encoding runs.
    let method = submitter
        .filter(|submitter| HasAttribute(&c.document, *submitter, "formmethod"))
        .map(|submitter| AttributeValue(c, submitter, "formmethod"))
        .unwrap_or_else(|| AttributeValue(c, form, "method"));
    if crate::core::loader::form_submission::FormSubmissionAttributes::ParseMethod(
        &method,
    ) == crate::core::html::forms::html_form_element::SubmitMethod::Dialog
    {
        CloseFormDialog(c, form, submitter);
        return;
    }
    if ReadNode(&c.document, form, |document, _, _| {
        document
            .SecurityContext()
            .IsSandboxed(weborigin::security::SandboxFlags::FORMS)
    })
    .unwrap_or(true)
    {
        return;
    }
    // The typed entry-list continuation carries source ownership through
    // lifecycle preparation; FrameLoader performs target scheduling only once.
    if let Some(callback) = &c.submit_form {
        let encoding = ReadNode(&c.document, form, |document, node, _| {
            interaction_event_dispatch::core::fileapi::form_data::FormData::EncodingFromAcceptCharset(
                node.FindAttribute("accept-charset")
                    .map_or("", |attribute| attribute.value.as_str()),
                document.EncodingName(),
            )
        })
        .unwrap_or("UTF-8");
        let mut prepared = PrepareFormEntryList(c, form, submitter, encoding);
        if let Ok(Some(prepared)) = &mut prepared {
            let token = match prepared {
                PrepareFormEntryListResult::Ready(pending) => &mut pending.token,
                PrepareFormEntryListResult::NeedsLifecycle(token) => token,
            };
            token.submission_scope = Some(submit_scope.clone());
            token.task_token = Some(task_token.clone());
        }
        callback(prepared);
    }
}
pub(crate) struct PageFormUserValidity<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    form: u64,
}
impl PageFormUserValidity<'_, '_> {
    pub(crate) fn ListedElements(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        ListedControls(self.c, self.form)
    }
    pub(crate) fn HasState(&self, control: &u64) -> bool {
        ReadNode(&self.c.document, *control, |document, _, index| {
            document.ClassSupportsFormStateRestore(index)
        })
        .unwrap_or(false)
    }
    pub(crate) fn ForceUserValid(&self, control: &u64) {
        let mut owner = self.c.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(*control) {
            document.ForceControlUserValid(index);
        }
    }
}

/// HTMLFormElement::SubmitDialog cc:875-879. Ordinary ancestors, including
/// the nearest closed dialog, are selected by the DOM owner. Closing itself
/// uses the existing source dialog lifecycle and queued close event.
pub fn CloseFormDialog(c: &InputTypeContext<'_>, form: u64, submitter: Option<u64>) {
    let dialog = ReadNode(&c.document, form, |document, _, index| {
        let mut parent = document.Node(index).Parent();
        while let Some(index) = parent {
            let node = document.Node(index);
            if IsElement(node, "dialog") {
                return Some(node.Id());
            }
            parent = node.Parent();
        }
        None
    })
    .flatten();
    let Some(dialog) = dialog else {
        return;
    };
    let result = submitter
        .and_then(|submitter| {
            ReadNode(&c.document, submitter, |_, node, _| {
                if IsElement(node, "input")
                    && node
                        .FindAttribute("type")
                        .is_some_and(|attribute| attribute.value.eq_ignore_ascii_case("image"))
                {
                    let point = c
                        .default_action_state
                        .FormControl(&c.document, submitter)
                        .map_or((0, 0), |state| state.image_point.get());
                    Rc::from(
                        format!("{},{}", point.0, point.1)
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                    )
                } else {
                    Rc::from(node.AttributeValueUTF16Slice("value").unwrap_or_default())
                }
            })
        })
        .unwrap_or_else(|| Rc::from([]));
    c.host.CloseDialog(dialog, result);
}

/// The DOM collection is borrowed from its existing retained owner at each
/// operation. This adapter carries identity and transaction capabilities only.
pub(crate) struct PageSelectOperations<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    node: u64,
    state: Rc<ListBoxSelectionState>,
}
impl PageSelectOperations<'_, '_> {
    // LayoutTheme h:168-169; LayoutThemeMac h:50-51.
    pub(crate) fn PopsMenuByArrowKeys(&self) -> bool {
        self.c.default_action_state.input_preferences.get().open_select_with_arrows
    }

    pub(crate) fn PopsMenuByReturnKey(&self) -> bool {
        !self.PopsMenuByArrowKeys()
    }

    pub(crate) fn UsesMetaAccelerator(&self) -> bool {
        self.c.default_action_state.input_preferences.get().keyboard.meta_accelerator
    }
    fn Host(&self) -> Rc<dyn super::select_control::SelectControlHost> {
        self.c
            .default_action_state
            .select_host
            .borrow()
            .clone()
            .expect("current Document select host")
    }
    fn NotifyAccessibility(
        &self,
        notification: super::select_control::SelectAccessibilityNotification,
    ) {
        if !self.c.HasExistingAXObjectCache() {
            return;
        }
        self.c.EmitOutput(interaction_output::ChromeEffect::ControlAccessibility {
            document: self.c.DocumentIdentity(),
            notification,
        });
    }
    fn Inner(&self) -> Option<u64> {
        ReadNode(&self.c.document, self.node, |document, _, select| {
            document
                .SelectInnerElement(select)
                .map(|inner| document.Node(inner).Id())
        })
        .flatten()
    }
    fn NotifyMenuActiveOption(&self, option: Option<&u64>) {
        if self.HasLayout(self.node) {
            if self.c.HasExistingAXObjectCache() {
                let state = self
                    .c
                    .default_action_state
                    .selects
                    .borrow()
                    .get(&self.node)
                    .expect("retained menu-list owner")
                    .menu_active_option
                    .clone();
                let document = self.c.DocumentIdentity();
                state.Update(self, option, |previous| {
                    self.c.EmitOutput(interaction_output::ChromeEffect::ControlAccessibility {
                        document,
                        notification: super::select_control::SelectAccessibilityNotification::ActiveMenuOptionChanged { select: self.node, previous },
                    })
                });
            }
        }
    }
    fn Collection(&self) -> Option<Rc<dom::persistent_document::DOMSelectCollection>> {
        ReadNode(&self.c.document, self.node, |d, _, select| {
            d.SelectCollection(select)
        })
    }
    fn Mutate(&self, mutation_type: DOMMutationType, id: u64, value: bool) {
        (self.c.emit_mutation)(&DOMMutation {
            mutation_type,
            target_node_id: id,
            bool_value: value,
            ..Default::default()
        });
    }
    /// Node::GetLayoutObject() is not null, read from the frame's view.
    fn HasLayout(&self, id: u64) -> bool {
        self.c
            .default_action_state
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
    pub(crate) fn ListLen(&self) -> usize {
        self.Collection().map_or(0, |c| c.ListItemNodeIds().len())
    }
    pub(crate) fn ListOption(&self, index: usize) -> Option<u64> {
        let id = *self.Collection()?.ListItemNodeIds().get(index)?;
        ReadNode(&self.c.document, id, |_, n, _| n.IsHTMLElement("option"))
            .unwrap_or(false)
            .then_some(id)
    }
    pub(crate) fn OptionLen(&self) -> usize {
        self.Collection().map_or(0, |c| c.OptionNodeIds().len())
    }
    pub(crate) fn Option(&self, index: usize) -> u64 {
        self.Collection().expect("live select").OptionNodeIds()[index]
    }
    pub(crate) fn ListIndex(&self, option: &u64) -> i32 {
        self.Collection()
            .and_then(|c| c.ListItemNodeIds().iter().position(|id| id == option))
            .map_or(-1, |i| i as i32)
    }
    pub(crate) fn Index(&self, option: &u64) -> i32 {
        self.Collection()
            .and_then(|c| c.OptionNodeIds().iter().position(|id| id == option))
            .map_or(-1, |i| i as i32)
    }
    pub(crate) fn Selected(&self, option: &u64) -> bool {
        ReadNode(&self.c.document, *option, |d, _, i| d.OptionSelected(i)).unwrap_or(false)
    }
    pub(crate) fn Disabled(&self, option: &u64) -> bool {
        IsDisabledFormControl(&self.c.document, *option)
    }
    pub(crate) fn DisplayNone(&self, option: &u64) -> bool {
        ReadNode(&self.c.document, *option, |d, _, i| {
            d.ResolvedStyleFor(i)
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| s.Display() == style_values::style_constants::EDisplay::kNone)
        })
        .unwrap_or(true)
    }
    pub(crate) fn OptionHasLayout(&self, option: &u64) -> bool {
        self.HasLayout(*option)
    }
    pub(crate) fn SetSelected(&self, option: &u64, selected: bool, skip_observer: bool) {
        (self.c.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetOptionSelectedState,
            target_node_id: *option,
            bool_value: selected,
            option_skip_mutation_observer: skip_observer,
            ..Default::default()
        });
    }
    pub(crate) fn SetDirty(&self, option: &u64) {
        self.Mutate(DOMMutationType::kSetOptionDirty, *option, true);
    }
    pub(crate) fn IsMultiple(&self) -> bool {
        HasAttribute(&self.c.document, self.node, "multiple")
    }
    pub(crate) fn NotifyFormStateChanged(&self) {
        if self.DocumentIsActive() {
            // HTMLFormControlElementWithState::NotifyFormStateChanged.
            self.c.EmitOutput(interaction_output::ChromeEffect::DidUpdateCurrentHistoryItem {
                document: self.c.DocumentIdentity(),
            });
        }
    }
    pub(crate) fn UsesMenuList(&self) -> bool {
        ReadNode(&self.c.document, self.node, |d, _, i| {
            d.SelectUsesMenuList(i)
        })
        .unwrap_or(true)
    }
    pub(crate) fn LastOnChangeOption(&self) -> Option<u64> {
        ReadNode(&self.c.document, self.node, |d, _, i| {
            d.SelectLastOnChangeOption(i).map(|o| d.Node(o).Id())
        })
        .flatten()
    }
    pub(crate) fn OptionHasOwnerSelect(&self, option: &u64) -> bool {
        ReadNode(&self.c.document, *option, |d, _, index| {
            d.OptionOwnerSelect(index).is_some()
        })
        .unwrap_or(false)
    }
    pub(crate) fn SelectedOption(&self) -> Option<u64> {
        (0..self.OptionLen())
            .map(|i| self.Option(i))
            .find(|o| self.Selected(o))
    }
    pub(crate) fn LastSelectedOption(&self) -> Option<u64> {
        (0..self.OptionLen())
            .rev()
            .map(|i| self.Option(i))
            .find(|o| self.Selected(o))
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn SetMultiSelectFocused(&self, option: &u64, focused: bool) {
        let Some(option) = self.c.Element(*option) else {
            return;
        };
        let mut state = self.c.interaction_state.borrow_mut();
        if focused {
            state.multi_select_focused_option = Some(option);
        } else if state.multi_select_focused_option == Some(option) {
            state.multi_select_focused_option = None;
        }
    }

    pub(crate) fn SpatialNavigationEnabled(&self) -> bool {
        false
    }
    pub(crate) fn BlockDirectionKeys(&self) -> (&'static str, &'static str) {
        ReadNode(&self.c.document, self.node, |d, _, i| {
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
    pub(crate) fn ListBoxSize(&self) -> i32 {
        let size = ReadNode(&self.c.document, self.node, |d, _, i| d.SelectSize(i)).unwrap_or(0);
        if size >= 1 {
            size as i32
        } else {
            4
        }
    }
    pub(crate) fn ScrollToOption(&self, option: Option<&u64>) {
        let Some(option) = option.copied() else {
            return;
        };
        // MenuList inherits SelectType's empty ScrollToOption virtual. The
        // list-box subtype owns the coalesced task and original option identity.
        if self.UsesMenuList() || !self.state.QueueScrollToOption(option) {
            return;
        }
        let state = self.state.clone();
        let host = self.Host();
        let task_host = host.clone();
        let document = Rc::downgrade(&self.c.document);
        let select_owner = ReadNode(&self.c.document, self.node, |document, _, select| {
            document.NodeHandle(select)
        })
        .expect("live select");
        host.PostUserInteractionTask(Box::new(move || {
            let Some(option) = state.TakeScrollOption() else {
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
    pub(crate) fn IsFinishedParsingChildren(&self) -> bool {
        ReadNode(&self.c.document, self.node, |document, _, select| {
            document.SelectIsFinishedParsingChildren(select)
        })
        .unwrap_or(false)
    }
    pub(crate) fn ListboxActiveIndexChanged(&self) {
        self.NotifyAccessibility(super::select_control::SelectAccessibilityNotification::ListboxActiveIndexChanged { select: self.node });
    }
    pub(crate) fn SetNeedsValidityCheck(&self) {
        self.Mutate(
            DOMMutationType::kSetControlNeedsValidityCheck,
            self.node,
            true,
        );
    }
    pub(crate) fn DispatchInputEvent(&self) {
        self.c.DispatchInputEvent(self.node);
    }
    pub(crate) fn DispatchChangeEvent(&self) {
        self.c.DispatchChangeEvent(self.node);
    }
    pub(crate) fn SelectMenuOption(&self, option: u64) {
        HTMLSelectElement::SelectMenuOptionWithOperations(self, option);
    }
    pub(crate) fn SubmitImplicitly(&self) {
        if let Some(form) = FormOwner(self.c, self.node) {
            HTMLFormElement::SubmitImplicitlyWithOperations(
                &PageImplicitSubmission {
                    c: self.c,
                    form,
                    event: None,
                },
                false,
            );
        }
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn HasLayoutObject(&self) -> bool {
        self.HasLayout(self.node)
    }
    pub(crate) fn IsDisabledFormControl(&self) -> bool {
        IsDisabledFormControl(&self.c.document, self.node)
    }
    pub(crate) fn IsAppearanceBase(&self) -> bool {
        ReadNode(&self.c.document, self.node, |d, _, i| {
            d.ResolvedStyleFor(i)
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| d.SelectSupportsBaseAppearance(i, s.EffectiveAppearance()))
        })
        .unwrap_or(false)
    }
    pub(crate) fn SetUserHasEditedTheField(&self) {
        SetUserEdited(self.c, self.node);
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn SetSelectionAutofillState(&self, state: u8) {
        (self.c.emit_mutation)(&DOMMutation {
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
    pub(crate) fn SelectedcontentSpecEnabled(&self) -> bool {
        ReadNode(&self.c.document, self.node, |d, _, _| {
            d.SelectSourceFeatures().selectedcontent_spec
        })
        .unwrap_or(false)
    }
    pub(crate) fn UpdateSelectedcontentsSingle(&self, option: Option<&u64>) {
        (self.c.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kUpdateSelectSelectedcontents,
            target_node_id: self.node,
            child_node_id: option.copied().unwrap_or(0),
            bool_value: false,
            ..Default::default()
        });
    }
    pub(crate) fn UpdateSelectedcontentsMultiple(&self) {
        (self.c.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kUpdateSelectSelectedcontents,
            target_node_id: self.node,
            bool_value: true,
            ..Default::default()
        });
    }
    pub(crate) fn DidSelectOption(&self, option: Option<u64>, flags: u32, update_popup: bool) {
        if self.UsesMenuList() {
            crate::core::html::forms::select_type::DidSelectMenuOptionWithOperations(
                self,
                option,
                flags,
                update_popup,
            );
        } else {
            self.state.DidSelectOption(self, option, flags);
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
        ReadNode(&self.c.document, self.node, |d, _, _| d.IsActive()).unwrap_or(false)
    }
    pub(crate) fn DidChangeSelectionInSelectControl(&self) {
        self.c.EmitOutput(interaction_output::ChromeEffect::DidChangeSelectionInSelectControl {
            document: self.c.DocumentIdentity(),
            select: self.node,
        });
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn NativePopupIsVisible(&self) -> bool {
        ReadNode(&self.c.document, self.node, |document, _, select| {
            document.SelectNativePopupIsVisible(select)
        })
        .unwrap_or(false)
    }
    pub(crate) fn UpdatePopupFromElement(&self) {
        self.c.EmitOutput(interaction_output::ChromeEffect::UpdatePopupFromElement {
            document: self.c.DocumentIdentity(),
            select: self.node,
        });
    }
    pub(crate) fn WillBeDestroyed(&self) -> bool {
        !ReadNode(&self.c.document, self.node, |document, _, select| {
            document.IsActive()
                && document.IsConnectedToDocument(select)
                && document.SelectUsesMenuList(select)
        })
        .unwrap_or(false)
    }
    pub(crate) fn DidUpdateActiveOption(&self, option: Option<&u64>) {
        self.NotifyMenuActiveOption(option);
    }
}
// The menu-list popup's owner reads and writes (MenuListSelectType,
// HTMLSelectElement and InternalPopupMenu members), for `menu_list_popup`.
impl PageSelectOperations<'_, '_> {
    /// The select's node id.
    pub(crate) fn Id(&self) -> u64 {
        self.node
    }
    /// The DOM owner identity of the select's Document.
    pub(crate) fn PopupDocumentIdentity(&self) -> u128 {
        self.c.DocumentIdentity()
    }
    /// The frame's SelectType services (its ChromeClient and lifecycle doors).
    pub(crate) fn PopupHost(&self) -> Rc<dyn super::select_control::SelectControlHost> {
        self.Host()
    }
    /// MenuListSelectType::PopupIsVisible (select_type.cc:882-890).
    pub(crate) fn PopupIsVisible(&self) -> bool {
        ReadNode(&self.c.document, self.node, |document, _, select| {
            document.SelectPopupIsVisible(select)
        })
        .unwrap_or(false)
    }
    /// MenuListSelectType::PickerIsPopover (select_type.cc:744-759).
    pub(crate) fn PickerIsPopover(&self) -> bool {
        let base_picker = ReadNode(&self.c.document, self.node, |d, _, select| {
            let host_base = d
                .ResolvedStyleFor(select)
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| d.SelectSupportsBaseAppearance(select, s.EffectiveAppearance()));
            let computed_picker_support = d
                .SelectPickerElement(select)
                .and_then(|picker| d.ResolvedStyleFor(picker))
                .and_then(|s| s.ComputedStyle())
                .map(|s| d.SelectSupportsBaseAppearance(select, s.EffectiveAppearance()));
            MenuListPopup::IsAppearanceBasePickerWithFacts(
                host_base,
                computed_picker_support,
                d.SelectCachedBasePickerAppearance(select),
            )
        })
        .unwrap_or(false);
        MenuListPopup::PickerIsPopoverWithFacts(
            base_picker,
            self.IsMultiple(),
            self.c.default_action_state.input_preferences.get().use_touch_select_menu,
        )
    }
    /// MenuListSelectType::SetNativePopupIsVisible (select_type.cc:892-899).
    pub(crate) fn SetNativePopupIsVisible(&self, visible: bool) {
        SetNativeSelectPopupIsVisible(&self.c.document, self.node, visible);
    }
    /// select_->Focus with FocusTrigger::kUserGesture
    /// (select_type.cc:487-490 for a mouse press, 577 for a key).
    pub(crate) fn FocusForPopup(&self, mouse: bool) {
        use crate::core::dom::element::SelectionBehaviorOnFocus;
        use crate::core::dom::focus_params::{FocusParams, FocusTrigger};
        use crate::core::html::focus_options::FocusOptions;
        use crate::public::mojom::input::focus_type::FocusType;
        let params = if mouse {
            FocusParams::new(
                SelectionBehaviorOnFocus::kRestore,
                FocusType::kMouse,
                None,
                Rc::new(FocusOptions::default()),
                FocusTrigger::kUserGesture,
            )
        } else {
            FocusParams::WithTrigger(FocusTrigger::kUserGesture)
        };
        self.c.host.FocusWithParams(self.node, &params);
    }
    /// HTMLSelectElement::index_to_select_on_cancel_.
    pub(crate) fn IndexToSelectOnCancel(&self) -> i32 {
        ReadNode(&self.c.document, self.node, |document, _, select| {
            document.SelectIndexToSelectOnCancel(select)
        })
        .unwrap_or(-1)
    }
    /// HTMLSelectElement::SetIndexToSelectOnCancel (html_select_element.cc:
    /// 1687-1690).
    pub(crate) fn SetIndexToSelectOnCancel(&self, index: i32) {
        {
            let mut owner = self.c.document.borrow_mut();
            let document = owner.GetDocumentMut();
            if let Some(select) = document.FindNodeById(self.node) {
                document.SetSelectIndexToSelectOnCancel(select, index);
            }
        }
        self.UpdateTextStyleAndContent();
    }
    /// HTMLSelectElement::VisibleBoundsInLocalRoot, in CSS pixels.
    pub(crate) fn VisibleBoundsInLocalRoot(
        &self,
    ) -> Option<interaction_output::core::page::popup_menu::PopupMenuAnchor> {
        self.c
            .default_action_state
            .SelectVisibleBoundsInLocalRoot(self.node)
    }
    /// InternalPopupMenu::WriteDocument's `selectedIndex` and `children`
    /// (internal_popup_menu.cc:414-442): one entry per list item.
    pub(crate) fn PopupMenuItems(
        &self,
    ) -> (i32, Vec<interaction_output::core::page::popup_menu::PopupMenuItem>) {
        use interaction_output::core::page::popup_menu::{PopupMenuItem, PopupMenuItemType};
        let Some(collection) = self.Collection() else {
            return (-1, Vec::new());
        };
        let ids: Vec<u64> = collection.ListItemNodeIds().iter().copied().collect();
        let mut selected_index = -1;
        let mut items = Vec::with_capacity(ids.len());
        for (list_index, id) in ids.into_iter().enumerate() {
            let list_index = list_index as i32;
            let item = ReadNode(&self.c.document, id, |d, node, index| {
                let attribute = |name: &str| {
                    node.FindAttribute(name)
                        .map_or_else(String::new, |attribute| attribute.value.to_string())
                };
                if IsElement(node, "option") {
                    Some((
                        PopupMenuItem {
                            item_type: PopupMenuItemType::Option,
                            list_index,
                            label: String::from_utf16_lossy(&d.OptionDisplayLabelUTF16(index)),
                            title: attribute("title"),
                            aria_label: attribute("aria-label"),
                            disabled: d.IsDisabledFormControl(index),
                            in_group: d.OptionOwnerOptgroup(index).is_some(),
                        },
                        d.OptionSelected(index),
                    ))
                } else if IsElement(node, "optgroup") {
                    // HTMLOptGroupElement::GroupLabelText: the label,
                    // whitespace stripped and simplified.
                    let label = attribute("label")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    Some((
                        PopupMenuItem {
                            item_type: PopupMenuItemType::OptGroup,
                            list_index,
                            label,
                            title: attribute("title"),
                            aria_label: attribute("aria-label"),
                            disabled: d.IsDisabledFormControl(index),
                            in_group: false,
                        },
                        false,
                    ))
                } else if IsElement(node, "hr") {
                    let in_group = node
                        .Parent()
                        .is_some_and(|parent| IsElement(d.Node(parent), "optgroup"));
                    Some((
                        PopupMenuItem {
                            item_type: PopupMenuItemType::Separator,
                            list_index,
                            label: String::new(),
                            title: attribute("title"),
                            aria_label: attribute("aria-label"),
                            disabled: d.IsDisabledFormControl(index),
                            in_group,
                        },
                        false,
                    ))
                } else {
                    None
                }
            })
            .flatten();
            if let Some((item, selected)) = item {
                // HTMLSelectElement::SelectedListIndex (cc:891-900).
                if selected && selected_index < 0 {
                    selected_index = list_index;
                }
                items.push(item);
            }
        }
        (selected_index, items)
    }
    /// WriteDocument's `isRTL` (internal_popup_menu.cc:447-448) and the base
    /// font size its ItemIterationContext serializes, in CSS pixels.
    pub(crate) fn PopupMenuStyle(&self) -> (bool, f64) {
        ReadNode(&self.c.document, self.node, |d, _, select| {
            d.ResolvedStyleFor(select)
                .and_then(|s| s.ComputedStyle())
                .map(|s| {
                    let zoom = s.EffectiveZoom().max(f32::MIN_POSITIVE);
                    (
                        !s.IsLeftToRightDirection(),
                        f64::from(s.ComputedFontSize() / zoom),
                    )
                })
        })
        .flatten()
        .unwrap_or((false, 13.0))
    }
    /// EventHandler::HandleTargetedMouseEvent(owner, event, type) of
    /// InternalPopupMenu::SetValueAndClosePopup (internal_popup_menu.cc:
    /// 646-669): a trusted, bubbling mouse event at the select.
    pub(crate) fn DispatchPopupMouseEvent(&self, kind: &str) {
        use interaction_event_dispatch::core::dom::events::event::EventClock as _;
        use interaction_event_dispatch::core::events::mouse_event::{
            MenuSourceType, MouseCoordinateContext, MouseEvent, MouseEventInit,
            SyntheticEventType,
        };
        let mut init = MouseEventInit::default();
        {
            let ui = &mut init.event_modifier_init.ui_event_init;
            ui.event_init.bubbles = true;
            ui.event_init.cancelable = true;
            ui.event_init.composed = true;
            if kind == "click" {
                ui.detail = 1;
            }
        }
        // DirectDispatchMousePointerEvent passes no pointer override.
        // MouseEventManager::DispatchMouseEvent (mouse_event_manager.cc:
        // 232-246 and .h:55-65) still constructs a PointerEvent for click.
        if kind == "click" {
            use interaction_event_dispatch::core::events::{
                pointer_event::{PointerEvent, PointerEventInit},
                pointer_event_factory::PointerEventFactory,
            };
            let event = PointerEvent::new(
                kind,
                &PointerEventInit {
                    mouse_event_init: init,
                    pointer_id: Some(PointerEventFactory::kInvalidId),
                    pointer_type: Some(String::new()),
                    ..Default::default()
                },
                self.c.clock.Now(),
                SyntheticEventType::kRealOrIndistinguishable,
                MenuSourceType::kNone,
                false,
                MouseCoordinateContext::default(),
            );
            self.c.DispatchEvent(self.node, EventRef::new(event));
            return;
        }
        let event = MouseEvent::new(
            kind,
            &init,
            self.c.clock.Now(),
            SyntheticEventType::kRealOrIndistinguishable,
            MenuSourceType::kNone,
            None,
            MouseCoordinateContext::default(),
        );
        self.c.DispatchEvent(self.node, EventRef::new(event));
    }
}
/// MenuListSelectType::SetNativePopupIsVisible over the Document's select
/// owner (select_type.cc:892-899).
fn SetNativeSelectPopupIsVisible(document: &InteractionDocument, id: u64, visible: bool) {
    let Ok(mut owner) = document.try_borrow_mut() else {
        return;
    };
    let document = owner.GetDocumentMut();
    let Some(select) = document.FindNodeById(id) else {
        return;
    };
    if !document.Node(select).IsHTMLElement("select")
        || document.SelectNativePopupIsVisible(select) == visible
    {
        return;
    }
    document.SetSelectNativePopupIsVisible(select, visible);
}
/// The menu-list popup of `select` closed in the embedder (InternalPopupMenu::
/// SetValueAndClosePopup / CancelPopup and DidClosePopup).
pub fn SelectPopupMenuDidClose(
    c: &InputTypeContext<'_>,
    select: u64,
    close: interaction_output::core::page::popup_menu::PopupMenuClose,
) {
    let Some(true) = ReadNode(&c.document, select, |document, node, index| {
        node.IsHTMLElement("select") && document.SelectUsesMenuList(index)
    }) else {
        return;
    };
    let (state, _) = c.default_action_state.Select(select, true);
    let owner = PageSelectOperations {
        c,
        node: select,
        state,
    };
    MenuListPopup::PopupDidClose(&owner, close);
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn DefaultSelected(&self, option: &u64) -> bool {
        HasAttribute(&self.c.document, *option, "selected")
    }
    pub(crate) fn SetDirtyState(&self, option: &u64, dirty: bool) {
        self.Mutate(DOMMutationType::kSetOptionDirty, *option, dirty);
    }
    pub(crate) fn Size(&self) -> u32 {
        ReadNode(&self.c.document, self.node, |d, _, i| d.SelectSize(i)).unwrap_or(0)
    }
    pub(crate) fn SetLastOnChangeOption(&self, option: Option<&u64>) {
        (self.c.emit_mutation)(&DOMMutation {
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
        let cancel = ReadNode(&self.c.document, self.node, |document, _, select| {
            document.SelectIndexToSelectOnCancel(select)
        })
        .unwrap_or(-1);
        let shown = crate::core::html::forms::select_type::MenuListOptionToBeShownWithOperations(self, cancel, self.IsAppearanceBase());
        let option_style = ReadNode(&self.c.document, self.node, |document, _, select| {
            document.SelectOptionStyleOwner(select)
        })
        .expect("current select style owner");
        let text = crate::core::html::forms::select_type::UpdateMenuListTextStyleWithOperations(self, shown.as_ref(), &option_style, self.IsAppearanceBase());
        self.NotifyMenuActiveOption(shown.as_ref());
        self.SetInnerTextNodeValue(&text);
        if self.HasLayoutBox() {
            self.AccessibilityTextChanged();
        }
    }
    pub(crate) fn SetResetNeedsValidityCheck(&self) {
        self.SetNeedsValidityCheck();
    }
    pub(crate) fn BaseResetImpl(&self) {
        self.Mutate(DOMMutationType::kSetControlUserEdited, self.node, false);
    }
}
impl PageSelectOperations<'_, '_> {
    pub(crate) fn SelectAutofillPopoverPreviewEnabled(&self) -> bool {
        ReadNode(&self.c.document, self.node, |document, _, _| {
            document
                .SelectSourceFeatures()
                .select_autofill_popover_preview
        })
        .unwrap_or(false)
    }
    pub(crate) fn SuggestedOption(&self) -> Option<u64> {
        ReadNode(&self.c.document, self.node, |document, _, select| {
            document
                .SelectSuggestedOption(select)
                .map(|option| document.Node(option).Id())
        })
        .flatten()
    }
    pub(crate) fn OptionTextIndentedToRespectGroupLabel(&self, option: &u64) -> Rc<[u16]> {
        ReadNode(&self.c.document, *option, |document, _, option| {
            document.OptionTextIndentedToRespectGroupLabel(option)
        })
        .unwrap_or_else(|| Rc::from([]))
    }
    pub(crate) fn OptionStyle(
        &self,
        option: &u64,
    ) -> foundation::Persistent<layout_style::style::computed_style::ComputedStyle> {
        ReadNode(&self.c.document, *option, |document, _, option| {
            document
                .ResolvedStyleFor(option)
                .map(|style| style.computed_style_owner.clone())
                .unwrap_or_default()
        })
        .unwrap_or_default()
    }
    pub(crate) fn MultipleOptionsSelectedText(&self, count: usize) -> Rc<[u16]> {
        self.Host().MultipleOptionsSelectedText(count)
    }
    pub(crate) fn InnerStyle(
        &self,
    ) -> foundation::Persistent<layout_style::style::computed_style::ComputedStyle> {
        self.Inner()
            .map(|inner| self.OptionStyle(&inner))
            .unwrap_or_default()
    }
    pub(crate) fn InnerHasLayoutObject(&self) -> bool {
        self.Inner().is_some_and(|inner| self.HasLayout(inner))
    }
    pub(crate) fn SetInnerModifiedStyleOutsideStyleRecalc(
        &self,
        style: foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
    ) {
        self.SetInnerComputedStyle(style.clone());
        if let Some(inner) = self.Inner() {
            self.Host()
                .SetInnerModifiedStyleOutsideStyleRecalc(inner, style);
        }
    }
    pub(crate) fn SetInnerComputedStyle(
        &self,
        style: foundation::Persistent<layout_style::style::computed_style::ComputedStyle>,
    ) {
        let mut owner = self.c.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(select) = document.FindNodeById(self.node) {
            document.SetSelectInnerComputedStyle(select, style);
        }
    }
    pub(crate) fn SetInnerTextNodeValue(&self, text: &[u16]) {
        let text_node = self.Inner().and_then(|inner| {
            ReadNode(&self.c.document, inner, |document, node, _| {
                node.Children()
                    .first()
                    .map(|&child| document.Node(child).Id())
            })
            .flatten()
        });
        if let Some(text_node) = text_node {
            (self.c.emit_mutation)(&DOMMutation {
                mutation_type: DOMMutationType::kSetTextContent,
                target_node_id: text_node,
                utf16_value: Some(Rc::from(text)),
                ..Default::default()
            });
        }
    }
    /// Node::GetLayoutBox() is not null, read from the frame's view.
    pub(crate) fn HasLayoutBox(&self) -> bool {
        let node = self.node;
        self.c
            .default_action_state
            .ReadSelectFrameView(|view| {
                view.LayoutOutput()
                    .and_then(|output| output.Node(node))
                    .is_some_and(|node| node.HitTestFacts().box_)
            })
            .unwrap_or(false)
    }
    pub(crate) fn AccessibilityTextChanged(&self) {
        self.NotifyAccessibility(
            super::select_control::SelectAccessibilityNotification::TextChanged {
                select: self.node,
            },
        );
    }
}
// Source HTMLSelectElement's TypeAheadDataSource, cc:1469-1483. List
// indices include optgroup/hr; disabled/non-option entries yield empty text.
impl TypeAheadDataSource for PageSelectOperations<'_, '_> {
    fn TextSettings(&self) -> Option<InteractionTextSettings> {
        self.c.default_action_state.TypeAheadSettings()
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
        ReadNode(&self.c.document, self.node, |d, _, select| {
            let host_base = d
                .ResolvedStyleFor(select)
                .and_then(|s| s.ComputedStyle())
                .is_some_and(|s| d.SelectSupportsBaseAppearance(select, s.EffectiveAppearance()));
            let computed_picker_support = d
                .SelectPickerElement(select)
                .and_then(|picker| d.ResolvedStyleFor(picker))
                .and_then(|s| s.ComputedStyle())
                .map(|s| d.SelectSupportsBaseAppearance(select, s.EffectiveAppearance()));
            let base_picker = MenuListPopup::IsAppearanceBasePickerWithFacts(
                host_base,
                computed_picker_support,
                d.SelectCachedBasePickerAppearance(select),
            );
            MenuListPopup::PickerIsPopoverWithFacts(
                base_picker,
                self.IsMultiple(),
                self.c.default_action_state.input_preferences.get().use_touch_select_menu,
            ) && d.SelectPopupIsVisible(select)
        })
        .unwrap_or(false)
    }
    pub(crate) fn OptionDisplayLabel(&self, option: &u64) -> Rc<[u16]> {
        ReadNode(&self.c.document, *option, |d, _, i| {
            d.OptionDisplayLabelUTF16(i)
        })
        .unwrap_or_else(|| Rc::from([]))
    }
    pub(crate) fn FocusOptionWithScriptTrigger(&self, option: &u64) {
        self.c.FocusWithScriptTrigger(*option);
    }
    pub(crate) fn TypeAheadListBoxOnChange(&self) {
        if !self.UsesMenuList() {
            self.state.ListBoxOnChange(self);
        }
    }
}
/// HTMLSelectElement::DefaultEventHandler (html_select_element.cc) ->
/// SelectType::DefaultEventHandler for the keyboard events, over the
/// select's retained list-box / type-ahead owners. A `<select>` is not an
/// HTMLInputElement and has no InputType.
pub fn SelectDefaultEventHandler(c: &InputTypeContext<'_>, node: u64, event: &DefaultEvent<'_>) {
    let multiple_menu = ReadNode(&c.document, node, |d, _, i| d.SelectUsesMenuList(i))
        .unwrap_or(true);
    let (state, type_ahead) = c.default_action_state.Select(node, multiple_menu);
    let operations = PageSelectOperations {
        c,
        node,
        state: state.clone(),
    };
    state.ForgetRemovedOptions(&operations);
    // HTMLSelectElement::DefaultEventHandler (html_select_element.cc:
    // 1380-1416) → MenuListSelectType::DefaultEventHandler's primary-button
    // mousedown (select_type.cc:454-528), which opens or hides the popup.
    if event.IsType("mousedown") && event.Button() == Some(0) && multiple_menu {
        let from_touch = event
            .Native()
            .borrow()
            .AsMouseEvent()
            .is_some_and(|mouse| mouse.FromTouch());
        if !operations.HasLayoutObject() || operations.IsDisabledFormControl() {
            return;
        }
        if !operations.IsAppearanceBase()
            && MenuListPopup::HandleMouseDown(&operations, from_touch)
        {
            event.SetDefaultHandled();
        }
        return;
    }
    let input = SelectEvent {
        kind: match event.TypeName().as_str() {
            "keydown" => "keydown",
            "keypress" => "keypress",
            _ => return,
        }
        .into(),
        keyboard: true,
        key: event.Key().clone(),
        key_code: event.KeyCode() as i32,
        char_code: event.CharCode() as i32,
        repeat: event.Repeat(),
        platform_time_us: Some(event.Native()).map_or(0, |native| {
            native
                .borrow()
                .BaseEvent()
                .PlatformTimeStamp()
                .ToInternalValue()
        }),
        shift: event.Modifiers().shift,
        ctrl: event.Modifiers().control,
        alt: event.Modifiers().alt,
        meta: event.Modifiers().meta,
        modifiers: i32::from(event.Modifiers().shift)
            | i32::from(event.Modifiers().control) << 1
            | i32::from(event.Modifiers().alt) << 2
            | i32::from(event.Modifiers().meta) << 3,
        ..Default::default()
    };
    if HTMLSelectElement::HandleKeyboardWithOperations(
        &operations,
        state.as_ref(),
        type_ahead.as_ref(),
        &input,
    ) {
        event.SetDefaultHandled();
    };
}
pub fn RefreshSelectTextStyleAndContent(c: &InputTypeContext<'_>, id: u64) {
    let Some(menu) = ReadNode(&c.document, id, |document, node, index| {
        node.IsHTMLElement("select")
            .then(|| document.SelectUsesMenuList(index))
    })
    .flatten() else {
        return;
    };
    let (state, _) = c.default_action_state.Select(id, menu);
    PageSelectOperations { c, node: id, state }.UpdateTextStyleAndContent();
}
pub fn SelectFinishedParsingChildren(c: &InputTypeContext<'_>, id: u64) {
    let Some(false) = ReadNode(&c.document, id, |document, node, index| {
        node.IsHTMLElement("select")
            .then(|| document.SelectUsesMenuList(index))
    })
    .flatten() else {
        return;
    };
    let (state, _) = c.default_action_state.Select(id, false);
    let owner = PageSelectOperations { c, node: id, state };
    owner.ScrollToOption(owner.SelectedOption().as_ref());
    owner.ListboxActiveIndexChanged();
}
pub fn ResetSelectControl(c: &InputTypeContext<'_>, id: u64) {
    let menu = ReadNode(&c.document, id, |d, _, i| d.SelectUsesMenuList(i)).unwrap_or(true);
    let (state, _) = c.default_action_state.Select(id, menu);
    let operations = PageSelectOperations { c, node: id, state };
    HTMLSelectElement::ResetWithOperations(&operations);
}

/// HTMLSelectElement::CanSelectAll/SelectAll over the retained list-box owner.
/// Returns false for a menu-list so FrameSelection continues with document
/// selection; a single-select list box is admitted and source SelectAll is a
/// handled no-op.
pub fn SelectAllSelectControl(c: &InputTypeContext<'_>, id: u64) -> bool {
    let menu = ReadNode(&c.document, id, |d, node, index| {
        node.IsHTMLElement("select")
            .then(|| d.SelectUsesMenuList(index))
    })
    .flatten()
    .unwrap_or(true);
    if menu {
        return false;
    }
    let (state, _) = c.default_action_state.Select(id, false);
    let operations = PageSelectOperations {
        c,
        node: id,
        state: state.clone(),
    };
    if operations.HasLayout(id) {
        state.SelectAll(&operations);
    }
    true
}

/// HTMLSelectElement::StopAutoscroll, cc:1375-1378; ListBoxSelectType's
/// retained change cache is read by the original ListBoxOnChange algorithm.
/// The context is borrowed only while this synchronous release runs.
pub fn StopSelectControlAutoscroll(c: &InputTypeContext<'_>, id: u64) {
    if !ReadNode(&c.document, id, |d, n, i| {
        n.IsHTMLElement("select") && !d.IsDisabledFormControl(i)
    })
    .unwrap_or(false)
    {
        return;
    }
    let menu = ReadNode(&c.document, id, |d, _, i| d.SelectUsesMenuList(i)).unwrap_or(true);
    if menu {
        return;
    }
    let (state, _) = c.default_action_state.Select(id, false);
    let operations = PageSelectOperations {
        c,
        node: id,
        state: state.clone(),
    };
    state.HandleMouseRelease(&operations);
}
// cpp: interaction/input_type.cc:442-466
pub fn IsDisabledFormControl(document: &InteractionDocument, id: u64) -> bool {
    ReadNode(document, id, |document, _, index| {
        document.IsDisabledFormControl(index)
    })
    .unwrap_or(false)
}
// cpp: interaction/input_type.cc:468-473
pub fn IsTextField(document: &InteractionDocument, id: u64) -> bool {
    ReadNode(document, id, |document, node, index| {
        node.IsHTMLElement("textarea")
            || document
                .InputType(index)
                .is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType)
    })
    .unwrap_or(false)
}

/// HTMLFormElement::SubmitImplicitly(event, from_implicit_submission_trigger)
/// for `form`; `event` is the event the control's default handler received.
pub fn SubmitImplicitly(
    c: &InputTypeContext<'_>,
    form: u64,
    event: Option<EventRef>,
    from_implicit_submission_trigger: bool,
) {
    HTMLFormElement::SubmitImplicitlyWithOperations(
        &PageImplicitSubmission { c, form, event },
        from_implicit_submission_trigger,
    );
}

pub(crate) struct PageImplicitSubmission<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    form: u64,
    /// The event HTMLFormElement::SubmitImplicitly received; None where the
    /// caller does not hand it over yet (select keyboard submission).
    event: Option<EventRef>,
}
impl PageImplicitSubmission<'_, '_> {
    pub(crate) fn ListedElements(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        ListedControls(self.c, self.form)
    }
    pub(crate) fn IsNativeFormControl(&self, control: &u64) -> bool {
        ReadNode(&self.c.document, *control, |document, _, index| {
            document.IsFormControlElement(index)
        })
        .unwrap_or(false)
    }
    pub(crate) fn CanBeSuccessfulSubmitButton(&self, control: &u64) -> bool {
        ReadNode(&self.c.document, *control, |document, _, index| {
            document.CanBeSuccessfulSubmitButton(index)
        })
        .unwrap_or(false)
    }
    pub(crate) fn IsSuccessfulSubmitButton(&self, control: &u64) -> bool {
        !IsDisabledFormControl(&self.c.document, *control)
            && self.CanBeSuccessfulSubmitButton(control)
    }
    pub(crate) fn CanTriggerImplicitSubmission(&self, control: &u64) -> bool {
        ReadNode(&self.c.document, *control, |document, _, index| {
            document
                .InputType(index)
                .is_some_and(dom::persistent_document::DOMInputType::IsTextFieldInputType)
        })
        .unwrap_or(false)
    }
    pub(crate) fn SubmitBehaviorIsEffectivelyDisabled(&self, _: &u64) -> Option<bool> {
        None
    }
    // Source html_form_element.cc SubmitImplicitly:
    // submit_button->DispatchSimulatedClick(&event).
    pub(crate) fn DispatchSimulatedClick(&self, control: &u64) {
        match &self.event {
            Some(event) => self.c.host.DispatchSimulatedClick(*control, event),
            None => self.c.host.DispatchSimulatedClickWithoutEvent(*control),
        }
    }
    pub(crate) fn PrepareForSubmission(&self) {
        SubmitForm(self.c, self.form, None, true);
    }
}

struct ListedControlIterator {
    owner: Rc<Vec<u64>>,
    index: usize,
}
impl Iterator for ListedControlIterator {
    type Item = u64;
    fn next(&mut self) -> Option<u64> {
        let result = self.owner.get(self.index).copied();
        self.index += usize::from(result.is_some());
        result
    }
}
fn ListedControls<'a>(
    c: &'a InputTypeContext<'_>,
    form: u64,
) -> Box<dyn Iterator<Item = u64> + 'a> {
    let owner = ReadNode(&c.document, form, |document, _, index| {
        document.ListedFormControlNodeIds(index)
    })
    .unwrap_or_default();
    Box::new(ListedControlIterator { owner, index: 0 })
}
fn EmitControlFlag(
    c: &InputTypeContext<'_>,
    node: u64,
    mutation_type: DOMMutationType,
    value: bool,
) {
    (c.emit_mutation)(&DOMMutation {
        mutation_type,
        target_node_id: node,
        bool_value: value,
        ..Default::default()
    });
}
pub(crate) struct PageFormReset<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    form: u64,
}
impl PageFormReset<'_, '_> {
    pub(crate) fn HasFrame(&self) -> bool {
        true
    }
    pub(crate) fn DispatchReset(
        &self,
    ) -> interaction_event_dispatch::core::dom::events::event_dispatch_result::DispatchEventResult {
        // Source html_form_element.cc reset():
        // DispatchEvent(*Event::CreateCancelableBubble(event_type_names::kReset)).
        let reset = NativeEvent::CreateCancelableBubble("reset", self.c.clock.as_ref());
        self.c.DispatchEvent(self.form, EventRef::new(reset))
    }
    pub(crate) fn ListedElements(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        ListedControls(self.c, self.form)
    }
    pub(crate) fn IsNativeFormControl(&self, control: &u64) -> bool {
        ReadNode(&self.c.document, *control, |document, _, index| {
            document.IsFormControlElement(index)
        })
        .unwrap_or(false)
    }
    pub(crate) fn ResetControl(&self, control: &u64) {
        let class = ReadNode(&self.c.document, *control, |document, _, index| {
            document.FormControlClass(index)
        })
        .flatten();
        use dom::DOMFormControlClass as C;
        let leaf = PageControlReset {
            c: self.c,
            node: *control,
        };
        match class {
            Some(C::Input) => ResetInputElement(&leaf),
            Some(C::TextArea) => HTMLTextAreaElement::ResetWithOperations(&leaf),
            Some(C::Select) => ResetSelectControl(self.c, *control),
            Some(C::Output) => {
                EmitControlFlag(self.c, *control, DOMMutationType::kResetOutput, false)
            }
            _ => {}
        }
    }
    pub(crate) fn IsElementInternals(&self, control: &u64) -> bool {
        ReadNode(&self.c.document, *control, |d, _, i| {
            d.IsFormAssociatedCustomElement(i)
        })
        .unwrap_or(false)
    }
    pub(crate) fn EnqueueFormResetCallback(&self, control: &u64) {
        let mut owner = self.c.document.borrow_mut();
        let d = owner.GetDocumentMut();
        if let Some(i) = d.FindNodeById(*control) {
            d.EnqueueElementInternalsFormReset(i);
        }
    }
    pub(crate) fn CancelActiveTool(&self) {
        self.c.EmitOutput(interaction_output::ChromeEffect::CancelActiveScriptTool {
            document: self.c.DocumentIdentity(),
            form: self.form,
        });
    }
    pub(crate) fn HasPage(&self) -> bool {
        self.c.default_action_state.select_host.borrow().is_some()
    }
    pub(crate) fn FormElementReset(&self) {
        self.c.EmitOutput(interaction_output::ChromeEffect::DidResetFormElement {
            document: self.c.DocumentIdentity(),
            form: self.form,
        });
    }
}
/// The live input / textarea a form reset reaches (HTMLInputElement::ResetImpl,
/// HTMLTextAreaElement::ResetImpl over the DOM control-state owner).
pub(crate) struct PageControlReset<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    node: u64,
}
impl PageControlReset<'_, '_> {
    fn BaseReset(&self) {
        EmitControlFlag(
            self.c,
            self.node,
            DOMMutationType::kSetControlUserEdited,
            false,
        );
    }
    fn SetNonDirty(&self, value: Rc<[u16]>) {
        let changed = ReadNode(&self.c.document, self.node, |document, _, index| {
            document.ControlValueUTF16(index).as_ref() != value.as_ref()
        })
        .unwrap_or(false);
        (self.c.emit_mutation)(&DOMMutation {
            mutation_type: DOMMutationType::kSetNonDirtyControlValue,
            target_node_id: self.node,
            utf16_value: Some(value),
            ..Default::default()
        });
        if changed {
            self.c.host.DidResetControlValue(self.node);
        }
    }
}
// HTMLInputElement::ResetImpl's virtuals, html_input_element.cc:1137-1147.
impl PageControlReset<'_, '_> {
    pub(crate) fn ValueMode(&self) -> ValueMode {
        let input_type = ReadNode(&self.c.document, self.node, |document, _, index| {
            document.InputType(index)
        })
        .flatten()
        .expect("reset native input class");
        let source = SourceType(input_type);
        ValueModeForType(source)
    }
    pub(crate) fn DefaultValue(&self) -> foundation::NullableUTF16String {
        foundation::NullableUTF16String::FromAttribute(
            ReadNode(&self.c.document, self.node, |document, _, index| {
                document.InputValueAttributeUTF16(index)
            })
            .flatten(),
        )
    }
    pub(crate) fn SetNonDirtyValue(&self, value: &foundation::NullableUTF16String) {
        self.SetNonDirty(value.Owner());
    }
    pub(crate) fn SetNeedsValidityCheck(&self) {
        EmitControlFlag(
            self.c,
            self.node,
            DOMMutationType::kSetControlNeedsValidityCheck,
            false,
        );
    }
    pub(crate) fn SetCheckedFromDefaultAttribute(&self) {
        SetChecked(
            self.c,
            self.node,
            HasAttribute(&self.c.document, self.node, "checked"),
        );
    }
    pub(crate) fn ClearDirtyCheckedness(&self) {
        EmitControlFlag(
            self.c,
            self.node,
            DOMMutationType::kSetControlCheckednessDirty,
            false,
        );
    }
    pub(crate) fn BaseResetImpl(&self) {
        self.BaseReset();
    }
    // HTMLTextAreaElement::ResetImpl's default value, the textarea's text.
    pub(crate) fn TextAreaDefaultValue(&self) -> Rc<[u16]> {
        ReadNode(&self.c.document, self.node, |document, _, index| {
            document.TextContentUTF16(index)
        })
        .unwrap_or_else(|| Rc::from([]))
    }
    // HTMLTextAreaElement::SetNonDirtyValue; the DOM owner places the caret.
    pub(crate) fn TextAreaSetNonDirtyValue(&self, value: &[u16], _: TextControlSetValueSelection) {
        self.SetNonDirty(Rc::from(value));
    }
}

pub fn SourceType(input_type: dom::persistent_document::DOMInputType) -> SourceInputType {
    use dom::persistent_document::DOMInputType as D;
    match input_type {
        D::kButton => SourceInputType::kButton,
        D::kColor => SourceInputType::kColor,
        D::kFile => SourceInputType::kFile,
        D::kHidden => SourceInputType::kHidden,
        D::kImage => SourceInputType::kImage,
        D::kNumber => SourceInputType::kNumber,
        D::kRange => SourceInputType::kRange,
        D::kReset => SourceInputType::kReset,
        D::kSubmit => SourceInputType::kSubmit,
        D::kRadio => SourceInputType::kRadio,
        D::kCheckbox => SourceInputType::kCheckbox,
        D::kDate => SourceInputType::kDate,
        D::kDateTimeLocal => SourceInputType::kDateTimeLocal,
        D::kMonth => SourceInputType::kMonth,
        D::kTime => SourceInputType::kTime,
        D::kWeek => SourceInputType::kWeek,
        D::kEmail => SourceInputType::kEmail,
        D::kPassword => SourceInputType::kPassword,
        D::kSearch => SourceInputType::kSearch,
        D::kTelephone => SourceInputType::kTelephone,
        D::kURL => SourceInputType::kURL,
        D::kText => SourceInputType::kText,
    }
}

/// Missing source payload/lifecycle input; no fallback data is synthesized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormDataAdmission {
    NotAForm { node: u64 },
    NeedsFormDataLayout { control: u64 },
    NeedsFileList { control: u64 },
    NeedsImageCoordinates { control: u64 },
    StaleSubmission { form: u64 },
    NeedsValidation(super::form_validation::ValidationRequired),
}
/// The frame task retains the submission version and the source Document.
/// Form attachment is checked synchronously by FinishEntryList, including
/// after formdata dispatch (html_form_element.cc:892-899,942-952).
#[derive(Clone, Debug)]
pub struct FormSubmissionScheduling {
    pub task: crate::core::html::forms::html_form_element::FormSubmissionTaskToken,
    pub document_token: [u64; 2],
}
/// A source form submission's stable identity across lifecycle preparation.
/// Values remain on the live DOM until the entry-list append stage.
#[derive(Clone)]
pub struct FormSubmissionToken {
    identity: dom::Node,
    document_token: [u64; 2],
    require_active_connected: bool,
    task_token:
        Option<crate::core::html::forms::html_form_element::FormSubmissionTaskToken>,
    form: u64,
    submitter: Option<u64>,
    encoding: Rc<str>,
    state: Rc<FormSubmissionState>,
    submission_scope: Option<
        Rc<crate::core::html::forms::html_form_element::OwnedFormSubmissionScope>,
    >,
}
impl FormSubmissionToken {
    pub fn SubmissionScope(
        &self,
    ) -> Option<
        Rc<crate::core::html::forms::html_form_element::OwnedFormSubmissionScope>,
    > {
        self.submission_scope.clone()
    }
    pub fn Scheduling(&self) -> Option<FormSubmissionScheduling> {
        Some(FormSubmissionScheduling {
            task: self.task_token.clone()?,
            document_token: self.document_token,
        })
    }
    pub fn Form(&self) -> u64 {
        self.form
    }
    pub fn Submitter(&self) -> Option<u64> {
        self.submitter
    }
    pub fn Encoding(&self) -> &str {
        &self.encoding
    }
    fn IsCurrent(&self, c: &InputTypeContext<'_>) -> bool {
        ReadNode(&c.document, self.form, |document, node, index| {
            document.Token() == self.document_token
                && document.NodeHandle(index) == self.identity
                && IsElement(node, "form")
                && (!self.require_active_connected
                    || (document.IsActive() && document.IsConnectedToDocument(index)))
        })
        .unwrap_or(false)
    }
}
impl std::fmt::Debug for FormSubmissionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FormSubmissionToken")
            .field("form", &self.form)
            .field("submitter", &self.submitter)
            .finish()
    }
}
/// Single-use entry-list continuation. Clones retain one source transaction;
/// only its first Finish can consume the mutable formdata owner.
#[derive(Clone)]
pub struct PendingFormEntryList {
    token: FormSubmissionToken,
    entries: Rc<
        RefCell<
            Option<crate::core::html::forms::html_form_element::PendingFormEntryList>,
        >,
    >,
}
impl PendingFormEntryList {
    pub fn Token(&self) -> &FormSubmissionToken {
        &self.token
    }
    pub fn Form(&self) -> u64 {
        self.token.Form()
    }
    pub fn Submitter(&self) -> Option<u64> {
        self.token.Submitter()
    }
}
impl std::fmt::Debug for PendingFormEntryList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingFormEntryList")
            .field("token", &self.token)
            .finish()
    }
}
#[derive(Clone, Debug)]
pub enum PrepareFormEntryListResult {
    Ready(PendingFormEntryList),
    NeedsLifecycle(FormSubmissionToken),
}
/// FormData::Create validates its optional submitter without preparing or
/// dispatching a form submission. Both paths share the source entry loop.
pub fn PrepareFormData(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
) -> Result<
    PrepareFormEntryListResult,
    interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError,
> {
    use interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError as E;
    if !ReadNode(&c.document, form, |_, node, _| IsElement(node, "form")).unwrap_or(false) {
        return Err(E::TypeError("The specified element is not a form element."));
    }
    let operations = PageRequestSubmit { c, form };
    if let Some(submitter) = submitter {
        if !operations.IsNativeFormControl(&submitter)
            || !operations.CanBeSuccessfulSubmitButton(&submitter)
        {
            return Err(E::TypeError(
                "The specified element is not a submit button.",
            ));
        }
        if !operations.IsOwnedByForm(&submitter) {
            return Err(E::NotFound(
                "The specified element is not owned by this form element.",
            ));
        }
    }
    PrepareFormEntryListForPurpose(c, form, submitter, "UTF-8", false)
        .map_err(FormDataConstructionErrorFor)?
        .ok_or(E::InvalidState("The form is constructing entry list."))
}
pub fn FormDataConstructionErrorFor(
    error: FormDataAdmission,
) -> interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError {
    use interaction_event_dispatch::core::fileapi::form_data_object::FormDataConstructionError as E;
    match error {
        FormDataAdmission::NotAForm { .. } => {
            E::TypeError("The specified element is not a form element.")
        }
        FormDataAdmission::StaleSubmission { .. } => {
            E::InvalidState("The form's Document changed during entry construction.")
        }
        FormDataAdmission::NeedsFormDataLayout { .. } => {
            E::InvalidState("FormData requires current form layout.")
        }
        FormDataAdmission::NeedsFileList { .. } => {
            E::InvalidState("FormData requires the input's FileList.")
        }
        FormDataAdmission::NeedsImageCoordinates { .. } => {
            E::InvalidState("FormData requires the image submitter's coordinates.")
        }
        FormDataAdmission::NeedsValidation(_) => {
            E::InvalidState("FormData entry construction cannot require constraint validation.")
        }
    }
}
pub fn PrepareFormEntryList(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
    encoding: &str,
) -> Result<Option<PrepareFormEntryListResult>, FormDataAdmission> {
    PrepareFormEntryListForPurpose(c, form, submitter, encoding, true)
}
fn PrepareFormEntryListForPurpose(
    c: &InputTypeContext<'_>,
    form: u64,
    submitter: Option<u64>,
    encoding: &str,
    require_active_connected: bool,
) -> Result<Option<PrepareFormEntryListResult>, FormDataAdmission> {
    let state = c
        .default_action_state
        .FormSubmission(&c.document, form)
        .ok_or(FormDataAdmission::NotAForm { node: form })?;
    let (identity, document_token) = ReadNode(&c.document, form, |document, _, index| {
        (document.NodeHandle(index), document.Token())
    })
    .ok_or(FormDataAdmission::NotAForm { node: form })?;
    ResumeFormEntryList(
        c,
        FormSubmissionToken {
            identity,
            document_token,
            require_active_connected,
            task_token: None,
            form,
            submitter,
            encoding: Rc::from(encoding),
            state,
            submission_scope: None,
        },
    )
}
pub fn ResumeFormEntryList(
    c: &InputTypeContext<'_>,
    token: FormSubmissionToken,
) -> Result<Option<PrepareFormEntryListResult>, FormDataAdmission> {
    if !token.IsCurrent(c) {
        return Err(FormDataAdmission::StaleSubmission { form: token.form });
    }
    // The embedding updates lifecycle outside the Interaction/Layout borrow.
    // This preflight precedes activation and entry-list side effects.
    let geometry_current = c.host.HasEditingGeometry()
        && c.host.EditingGeometryRevision()
            == Some(c.document.borrow().GetMeasurementGeometryRevision())
        && {
            let owner = c.document.borrow();
            let style = owner.GetDocument().StyleState();
            !style.all_dirty
                && style.changes.is_empty()
                && style.geometry_input_nodes.is_empty()
                && style.editing_input_nodes.is_empty()
        };
    if !geometry_current
        && ListedControls(c, token.form).any(|control| {
            ReadNode(&c.document, control, |document, node, index| {
                document.FormControlClass(index) == Some(dom::DOMFormControlClass::TextArea)
                    && !document.IsDisabledFormControl(index)
                    && node
                        .AttributeValueUTF16Slice("name")
                        .is_some_and(|name| !name.is_empty())
            })
            .unwrap_or(false)
        })
    {
        return Ok(Some(PrepareFormEntryListResult::NeedsLifecycle(token)));
    }
    let activated = token
        .submitter
        .and_then(|control| c.default_action_state.FormControl(&c.document, control))
        .map(|state| state.activated.clone());
    let entries = HTMLFormElement::PrepareEntryListWithOperations(
        token.state.clone(),
        activated,
        &token.encoding,
        &PageFormEntries {
            c,
            form: token.form,
        },
    )?;
    Ok(entries.map(|entries| {
        PrepareFormEntryListResult::Ready(PendingFormEntryList {
            token,
            entries: Rc::new(RefCell::new(Some(entries))),
        })
    }))
}
pub fn FinishEntryList(
    c: &InputTypeContext<'_>,
    pending: PendingFormEntryList,
) -> Result<Rc<interaction_event_dispatch::core::fileapi::form_data::FormData>, FormDataAdmission> {
    let entries =
        pending
            .entries
            .borrow_mut()
            .take()
            .ok_or(FormDataAdmission::StaleSubmission {
                form: pending.token.form,
            })?;
    if !pending.token.IsCurrent(c) {
        return Err(FormDataAdmission::StaleSubmission {
            form: pending.token.form,
        });
    }
    let data = entries.Finish(&PageFormEntries {
        c,
        form: pending.token.form,
    });
    if !pending.token.IsCurrent(c) {
        return Err(FormDataAdmission::StaleSubmission {
            form: pending.token.form,
        });
    }
    Ok(data)
}
/// Source ConstructEntryList with no submitter, used by form.submit(). The
/// returned owner is the one exposed synchronously to formdata listeners.
pub fn ConstructFormEntryList(
    c: &InputTypeContext<'_>,
    form: u64,
    encoding: &str,
) -> Result<
    Option<Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>>,
    FormDataAdmission,
> {
    let state = c
        .default_action_state
        .FormSubmission(&c.document, form)
        .ok_or(FormDataAdmission::NotAForm { node: form })?;
    HTMLFormElement::ConstructEntryListWithOperations(
        state.EntryList(),
        None::<u64>,
        encoding,
        &PageFormEntries { c, form },
    )
}
pub(crate) struct PageFormEntries<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    form: u64,
}
/// The live control a form's entry list reads (ListedElement::AppendToFormData
/// over the DOM control-state owner).
pub(crate) struct PageControlFormData<'a, 'b> {
    c: &'a InputTypeContext<'b>,
    node: u64,
}
impl PageControlFormData<'_, '_> {
    fn Attribute(&self, name: &str) -> Rc<[u16]> {
        ReadNode(&self.c.document, self.node, |_, node, _| {
            node.AttributeValueUTF16Slice(name).map(Rc::from)
        })
        .flatten()
        .unwrap_or_default()
    }
    fn Direction(&self) -> Option<(Rc<[u16]>, Rc<[u16]>)> {
        ReadNode(&self.c.document, self.node, |document, node, index| {
            node.AttributeValueUTF16Slice("dirname")
                .map(|name| (Rc::from(name), document.TextControlDirectionForFormData(index)))
        })
        .flatten()
    }
}
impl crate::core::html::forms::input_type::InputFormDataOperations
    for PageControlFormData<'_, '_>
{
    fn NameForFormData(&self) -> Rc<[u16]> {
        self.Attribute("name")
    }
    fn ValueForFormData(&self) -> Rc<[u16]> {
        ReadNode(&self.c.document, self.node, |document, _, index| {
            document.ControlValueUTF16(index)
        })
        .unwrap_or_default()
    }
    fn ValueOrDefaultLabelForFormData(&self) -> Rc<[u16]> {
        ReadNode(&self.c.document, self.node, |document, _, index| {
            document.InputValueOrDefaultLabelUTF16(index)
        })
        .unwrap_or_default()
    }
    fn FilesForFormData(
        &self,
    ) -> Option<Rc<interaction_event_dispatch::core::fileapi::file_list::FileList>> {
        ReadNode(&self.c.document, self.node, |document, _, index| {
            document.InputFiles(index)
        })
        .flatten()
    }
    fn ImageCoordinatesForFormData(&self) -> Option<(i32, i32)> {
        Some(
            self.c
                .default_action_state
                .FormControl(&self.c.document, self.node)?
                .image_point
                .get(),
        )
    }
}
impl PageFormEntries<'_, '_> {
    pub(crate) fn ListedElements(&self) -> Box<dyn Iterator<Item = u64> + '_> {
        ListedControls(self.c, self.form)
    }
    pub(crate) fn SetActivatedSubmit(&self, control: &u64, value: bool) {
        if let Some(state) = self
            .c
            .default_action_state
            .FormControl(&self.c.document, *control)
        {
            state.activated.set(value);
        }
    }
    pub(crate) fn IsDisabledForFormData(&self, node: &u64) -> bool {
        ReadNode(&self.c.document, *node, |d, _, i| {
            d.IsDisabledFormControl(i)
        })
        .unwrap_or(true)
    }
    pub(crate) fn IsNonEmptyPasswordControl(&self, node: &u64) -> bool {
        ReadNode(&self.c.document, *node, |d, _, i| {
            d.InputType(i) == Some(dom::persistent_document::DOMInputType::kPassword)
                && !d.ControlValueUTF16(i).is_empty()
        })
        .unwrap_or(false)
    }
    pub(crate) fn AppendToFormData(
        &self,
        node: &u64,
        data: &mut interaction_event_dispatch::core::fileapi::form_data::FormData,
    ) -> Result<(), FormDataAdmission> {
        use crate::core::html::forms::input_type::{
            FormDataAppendAdmission, InputType as SourceInput,
        };
        let control = PageControlFormData {
            c: self.c,
            node: *node,
        };
        if ReadNode(&self.c.document, *node, |d, _, i| {
            if !d.IsFormAssociatedCustomElement(i) {
                return false;
            }
            d.AppendElementInternalsToFormData(i, data);
            true
        })
        .unwrap_or(false)
        {
            return Ok(());
        }
        let class = ReadNode(&self.c.document, *node, |d, _, i| d.FormControlClass(i)).flatten();
        match class {
            Some(dom::DOMFormControlClass::Input) => {
                let kind = ReadNode(&self.c.document, *node, |d, _, i| d.InputType(i))
                    .flatten()
                    .expect("native input type");
                let kind = SourceType(kind);
                let direction = if SourceInput::IsAutoDirectionalityFormAssociatedForType(kind) {
                    control.Direction()
                } else {
                    None
                };
                SourceInput::AppendSupportedWithOperations(
                    kind,
                    &control,
                    Checked(self.c, *node),
                    self.c
                        .default_action_state
                        .FormControl(&self.c.document, *node)
                        .is_some_and(|state| state.activated.get()),
                    direction,
                    data,
                )
                .map_err(|gap| match gap {
                    FormDataAppendAdmission::FileList => {
                        FormDataAdmission::NeedsFileList { control: *node }
                    }
                    FormDataAppendAdmission::ImageCoordinates => {
                        FormDataAdmission::NeedsImageCoordinates { control: *node }
                    }
                })
            }
            Some(dom::DOMFormControlClass::Button) => {
                use crate::core::html::forms::html_button_element::HTMLButtonElement;
                HTMLButtonElement::AppendWithOperations(
                    HTMLButtonElement::TypeForAttributes(
                        &AttributeValue(self.c, *node, "type"),
                        HasAttribute(&self.c.document, *node, "command"),
                    ),
                    self.c
                        .default_action_state
                        .FormControl(&self.c.document, *node)
                        .is_some_and(|state| state.activated.get()),
                    control.Attribute("name"),
                    control.Attribute("value"),
                    data,
                );
                Ok(())
            }
            Some(dom::DOMFormControlClass::Select) => {
                let collection = ReadNode(&self.c.document, *node, |d, _, i| d.SelectCollection(i))
                    .expect("native select");
                HTMLSelectElement::AppendWithOperations(
                    &PageSelectFormData {
                        control,
                        collection,
                    },
                    data,
                );
                Ok(())
            }
            Some(dom::DOMFormControlClass::TextArea) => {
                HTMLTextAreaElement::AppendWithOperations(&control, data)
            }
            // Source ListedElement::AppendToFormData is empty for these
            // non-submittable built-ins (listed_element.h:92).
            Some(
                dom::DOMFormControlClass::Fieldset
                | dom::DOMFormControlClass::Output
                | dom::DOMFormControlClass::Object,
            )
            | None => Ok(()),
        }
    }
    pub(crate) fn DispatchFormData(
        &self,
        data: Rc<interaction_event_dispatch::core::fileapi::form_data_object::FormDataObject>,
    ) {
        self.c.host.DispatchFormData(self.form, data);
    }
}
pub(crate) struct PageSelectFormData<'a, 'b> {
    control: PageControlFormData<'a, 'b>,
    collection: Rc<dom::DOMSelectCollection>,
}
impl PageSelectFormData<'_, '_> {
    pub(crate) fn NameForFormData(&self) -> Rc<[u16]> {
        self.control.Attribute("name")
    }
    pub(crate) fn OptionLen(&self) -> usize {
        self.collection.OptionNodeIds().len()
    }
    pub(crate) fn Option(&self, index: usize) -> u64 {
        self.collection.OptionNodeIds()[index]
    }
    pub(crate) fn Selected(&self, option: &u64) -> bool {
        ReadNode(&self.control.c.document, *option, |d, _, i| {
            d.OptionSelected(i)
        })
        .unwrap_or(false)
    }
    pub(crate) fn IsDisabled(&self, option: &u64) -> bool {
        ReadNode(&self.control.c.document, *option, |d, _, i| {
            d.IsDisabledFormControl(i)
        })
        .unwrap_or(true)
    }
    pub(crate) fn ValueForFormData(&self, option: &u64) -> Rc<[u16]> {
        ReadNode(&self.control.c.document, *option, |d, _, i| {
            d.OptionValueUTF16(i)
        })
        .unwrap_or_default()
    }
}
// HTMLTextAreaElement::AppendToFormData's reads, html_text_area_element.cc:363-377.
impl PageControlFormData<'_, '_> {
    pub(crate) fn UpdateStyleAndLayoutForForm(&self) -> Result<(), FormDataAdmission> {
        if !self.c.host.AssertEditingGeometryPrepared() {
            return Err(FormDataAdmission::NeedsFormDataLayout { control: self.node });
        }
        Ok(())
    }
    pub(crate) fn WrapAttribute(&self) -> Rc<[u16]> {
        self.Attribute("wrap")
    }
    pub(crate) fn ValueWithHardLineBreaks(&self) -> Result<Rc<[u16]>, FormDataAdmission> {
        if !self.c.host.HasEditingGeometry() {
            return Err(FormDataAdmission::NeedsFormDataLayout { control: self.node });
        }
        let editor = ReadNode(&self.c.document, self.node, |document, _, index| {
            document
                .TextControlInnerEditorElement(index)
                .map(|editor| document.Node(editor).Id())
        })
        .flatten();
        Ok(editor
            .and_then(|editor| self.c.host.TextControlValueWithHardLineBreaks(editor).flatten())
            .unwrap_or_else(|| {
                crate::core::html::forms::input_type::InputFormDataOperations::ValueForFormData(
                    self,
                )
            }))
    }
    pub(crate) fn DirnameAndDirectionForFormData(&self) -> Option<(Rc<[u16]>, Rc<[u16]>)> {
        self.Direction()
    }
}

impl PageSelectOperations<'_, '_> {
    pub(crate) fn ValueForFormState(&self, option: &u64) -> Rc<[u16]> {
        ReadNode(&self.c.document, *option, |document, _, index| {
            document.OptionValueUTF16(index)
        })
        .expect("resident form-state option")
    }
}
/// HTMLInputElement/HTMLTextAreaElement/HTMLSelectElement source virtuals.
/// History reads the same canonical value/selectedness owners as script and
/// default actions; no entry-list or CSSOM serialization is involved.
pub fn SaveFormControlState(c: &InputTypeContext<'_>, node: u64) -> Vec<Rc<[u16]>> {
    if let Some(state) = ReadNode(&c.document, node, |document, _, index| {
        document
            .IsFormAssociatedCustomElement(index)
            .then(|| document.SaveElementInternalsFormControlState(index))
    })
    .flatten()
    {
        return state;
    }
    if let Some(fields) = super::form_validation::SaveTemporalFields(c, node) {
        return fields;
    }
    use crate::core::html::forms::{
        base_checkable_input_type::BaseCheckableInputType, file_input_type,
        input_type_view::SaveFormControlStateWithValues,
    };
    let class = ReadNode(&c.document, node, |document, _, index| {
        document.FormControlClass(index)
    })
    .flatten();
    match class {
        Some(dom::DOMFormControlClass::Select) => {
            let menu = ReadNode(&c.document, node, |document, _, index| {
                document.SelectUsesMenuList(index)
            })
            .expect("live select");
            let (state, _) = c.default_action_state.Select(node, menu);
            HTMLSelectElement::SaveFormControlStateWithOperations(&PageSelectOperations {
                c,
                node,
                state,
            })
        }
        Some(dom::DOMFormControlClass::TextArea) => {
            ReadNode(&c.document, node, |document, _, index| {
                HTMLTextAreaElement::SaveFormControlStateWithValue(
                    document.HasDirtyControlValue(index),
                    document.ControlValueUTF16(index),
                )
            })
            .expect("live textarea")
        }
        Some(dom::DOMFormControlClass::Input) => {
            ReadNode(&c.document, node, |document, _, index| {
                match document.InputType(index).expect("input type owner") {
                    dom::DOMInputType::kRadio | dom::DOMInputType::kCheckbox => {
                        vec![BaseCheckableInputType::SaveFormControlStateWithChecked(
                            document.ControlChecked(index),
                        )
                        .encode_utf16()
                        .collect::<Vec<_>>()
                        .into()]
                    }
                    dom::DOMInputType::kFile => file_input_type::SaveFormControlState(
                        document
                            .InputFiles(index)
                            .expect("file list owner")
                            .as_ref(),
                        document.FormControllerDropReferencedFilePaths(),
                    ),
                    _ => SaveFormControlStateWithValues(
                        document.ControlValueUTF16(index),
                        document
                            .InputValueAttributeUTF16(index)
                            .unwrap_or_else(|| Rc::from([])),
                    ),
                }
            })
            .expect("live input")
        }
        _ => unreachable!("FormController only enumerates source stateful classes"),
    }
}
pub fn RestoreFormControlState(
    c: &InputTypeContext<'_>,
    node: u64,
    state: &[Rc<[u16]>],
    reader: Option<std::sync::Arc<dyn fileapi::NativeFileReader>>,
) -> Result<(), navigation_history::FormStateRestoreError> {
    if ReadNode(&c.document, node, |document, _, index| {
        document.IsFormAssociatedCustomElement(index)
    })
    .unwrap_or(false)
    {
        let (value, state) = dom::Document::DecodeElementInternalsFormControlState(state, reader)?;
        let mut owner = c.document.borrow_mut();
        let document = owner.GetDocumentMut();
        if let Some(index) = document.FindNodeById(node) {
            document.RestoreElementInternalsFormControlState(index, value, state);
        }
        return Ok(());
    }
    if super::form_validation::RestoreTemporalFields(c, node, state) {
        return Ok(());
    }
    let class = ReadNode(&c.document, node, |document, _, index| {
        document.FormControlClass(index)
    })
    .flatten();
    match class {
        Some(dom::DOMFormControlClass::Select) => {
            let menu = ReadNode(&c.document, node, |document, _, index| {
                document.SelectUsesMenuList(index)
            })
            .expect("live select");
            let (selected, _) = c.default_action_state.Select(node, menu);
            HTMLSelectElement::RestoreFormControlStateWithOperations(
                &PageSelectOperations {
                    c,
                    node,
                    state: selected,
                },
                state,
            );
        }
        Some(dom::DOMFormControlClass::Input)
            if ReadNode(&c.document, node, |document, _, index| {
                document.InputType(index) == Some(dom::DOMInputType::kFile)
            })
            .unwrap_or(false) =>
        {
            let reader = reader
                .ok_or(navigation_history::FormStateRestoreError::NativeFileReaderUnavailable)?;
            if let Some(files) =
                crate::core::html::forms::file_input_type::RestoreFormControlState(
                    state, reader,
                )?
            {
                let mut owner = c.document.borrow_mut();
                let document = owner.GetDocumentMut();
                let index = document.FindNodeById(node).expect("live file input");
                document.AssignInputFiles(index, files);
            }
            dom::attribute_lifecycle::DrainAttributeLifecycle(&c.document);
        }
        Some(dom::DOMFormControlClass::Input)
            if ReadNode(&c.document, node, |document, _, index| {
                document.InputType(index).is_some_and(|kind| {
                    matches!(
                        kind,
                        dom::DOMInputType::kRadio | dom::DOMInputType::kCheckbox
                    )
                })
            })
            .unwrap_or(false) =>
        {
            SetChecked(c, node, state[0].as_ref() == [111, 110]);
        }
        Some(dom::DOMFormControlClass::Input | dom::DOMFormControlClass::TextArea) => {
            (c.emit_mutation)(&DOMMutation {
                mutation_type: DOMMutationType::kSetControlValue,
                target_node_id: node,
                utf16_value: Some(state[0].clone()),
                ..Default::default()
            });
            c.host.DidResetControlValue(node);
        }
        _ => {}
    }
    Ok(())
}
