//! Door injection of the host-object namespace host: the Page's callback
//! types (`DOMBindingsHost`) the facade carries to the areas, and the
//! realm services record that holds them next to the realm's Event
//! wrappers (`webapi_events::realm_events::RealmEvents`).
use super::*;
use javascript::javascript_runtime::JavaScriptHostRuntime;

// The HTML area's Page doors (Blink core/html: the CloseWatcher stack, form
// validation and FormData construction; `webapi_html::doors`).
pub use webapi_html::doors::{CloseWatcherHost, FormDataConstructor, FormValidationHandler};

/// Dispatches a script-dispatched Blink Event at its target (the events
/// area's door type).
pub use webapi_events::realm_events::SyntheticEventHandler;
pub type DocumentEditorCommandHandler = Rc<
    dyn Fn(
        interaction::DocumentEditorCommandOperation,
        &str,
        &str,
        &mut dyn JavaScriptHostRuntime,
    ) -> Result<
        interaction::DocumentEditorCommandResult,
        interaction::event_dispatcher::EditorCommandError,
    >,
>;
/// WebAPI checks the optional union while Browser holds Interaction's opaque
/// prepared command transaction. The editing engine never reads script values.
pub type DocumentEditorCommandValueCheck<'a> =
    dyn FnMut(bool, &mut dyn JavaScriptHostRuntime) -> Result<String, HostResult> + 'a;
pub type DocumentEditorCommandExecutor = Rc<
    dyn Fn(
        &str,
        &mut DocumentEditorCommandValueCheck<'_>,
        &mut dyn JavaScriptHostRuntime,
    ) -> HostResult,
>;

/// DOMSelection is owned by Interaction's retained FrameSelection.  WebAPI
/// only projects boundary values and routes mutations; it never stores a
/// second selection or derives one from JavaScript wrapper state.
#[derive(Clone)]
pub struct DOMSelectionHost {
    pub read: Rc<dyn Fn() -> Option<interaction::DOMSelectionSnapshot>>,
    pub write: Rc<dyn Fn(Option<dom::DOMStaticRange>) -> bool>,
    pub text: Rc<dyn Fn() -> Vec<u16>>,
}

/// Text-control selection remains owned by Interaction's retained
/// SelectionState. WebAPI only performs Web IDL conversion and projects the
/// primitive offsets/direction.
#[derive(Clone)]
pub struct TextControlSelectionHost {
    pub read: Rc<dyn Fn(HostObjectId) -> Option<interaction::TextControlSelectionSnapshot>>,
    pub write: Rc<dyn Fn(HostObjectId, usize, usize, bool) -> bool>,
}

pub type DOMEventTargetResolver = Rc<
    dyn Fn(HostObjectId) -> Option<interaction::dispatch::core::dom::events::event::EventTargetRef>,
>;
pub type DOMWindowViewConverter = Rc<
    dyn Fn(
        &HostValue,
        &mut dyn JavaScriptHostRuntime,
    ) -> Option<interaction::dispatch::core::events::ui_event::AbstractViewRef>,
>;
pub type DOMWindowViewProjector = Rc<
    dyn Fn(&interaction::dispatch::core::events::ui_event::AbstractViewRef) -> Option<HostValue>,
>;

/// HTMLFrameOwnerElement's nullable browsing-context projections. The host
/// resolves these from its resident Frame owner, including current security
/// origin; bindings never create a second Page or infer a document from ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameProperty {
    ContentWindow,
    ContentDocument,
}
pub type FramePropertyGetter =
    Rc<dyn Fn(HostObjectId, FrameProperty, &mut dyn JavaScriptHostRuntime) -> HostResult>;

#[derive(Clone, Copy, Debug, Default)]
pub struct DocumentFocusState {
    pub active_element: Option<HostObjectId>,
    pub has_focus: bool,
}

#[derive(Default)]
pub struct DOMBindingsHost {
    pub execute_document_editor_command: Option<DocumentEditorCommandExecutor>,
    pub document_editor_command: Option<DocumentEditorCommandHandler>,
    pub selection: Option<DOMSelectionHost>,
    pub text_control_selection: Option<TextControlSelectionHost>,
    /// Maps this original Document's wrapper id to its existing Interaction
    /// dispatch target. WebAPI never constructs a parallel DOM target owner.
    pub resolve_event_target: Option<DOMEventTargetResolver>,
    /// Existing LocalFrame Window/proxy bindings supply cross-realm conversion
    /// and projection. No WebAPI-owned Window or Frame identity table is made.
    pub convert_window_view: Option<DOMWindowViewConverter>,
    pub project_window_view: Option<DOMWindowViewProjector>,
    /// Original Frame's CSS-to-physical LayoutZoomFactor for drag locations.
    pub read_layout_zoom: Option<Rc<dyn Fn() -> f32>>,
    /// Retain the same CachedImage resource; Raster remains embedding-owned.
    pub retain_drag_image: Option<
        Rc<
            dyn Fn(
                Rc<dom::persistent_document::DOMImageResourceContent>,
            ) -> Rc<
                dyn interaction::dispatch::core::clipboard::data_transfer::DragImageResource,
            >,
        >,
    >,
    /// Live page/frame focus projected for this original Document identity.
    pub read_document_focus: Option<Rc<dyn Fn(u128) -> Option<DocumentFocusState>>>,
    pub validate_form: Option<FormValidationHandler>,
    pub read_frame: Option<FramePropertyGetter>,
    /// Page supplies its clock domain. Standalone bindings use a real local
    /// monotonic host clock when no embedding override is supplied.
    pub event_clock: Option<Rc<dyn interaction::dispatch::core::dom::events::event::EventClock>>,
    pub dispatch_synthetic: Option<SyntheticEventHandler>,
    /// Same Style source and the fetcher's read-only policy slot. Bindings only
    /// route the current Document/world; parser decisions remain inside Style.
    pub cssom_document: Option<(
        Rc<style::DocumentCSSOMSource>,
        foundation::referrer_policy::ReferrerPolicyReadHandle,
    )>,
    pub submit_form: Option<webapi_html::doors::SubmitFormHandler>,
    /// The animation area's door (`webapi_animation::doors`): the
    /// Document's AnimationEngine.
    pub animation: Option<Rc<dyn webapi_animation::doors::AnimationHost>>,
    /// CSS area doors (`webapi_css::doors`).
    /// Update normal style, then ensure the queried element's computed style.
    pub update_style: Option<webapi_css::doors::UpdateStyleForNode>,
    pub emit_style_sheet: Option<webapi_css::doors::EmitStyleSheet>,
    /// A constructed stylesheet or TreeScope adoption changed without a DOM
    /// node mutation. Page schedules the ordinary style lifecycle.
    pub invalidate_style: Option<webapi_css::doors::InvalidateStyle>,
    /// None means this used metric is not applicable (for example CSS width
    /// on a non-replaced inline); CSSOM then serializes the computed value.
    pub read_metric: Option<webapi_dom::doors::ReadUsedMetric>,
    /// HTMLElement.innerText's getter: the Page's ElementInnerTextCollector
    /// over the layout tree (`webapi_html::doors::ReadInnerText`).
    pub read_inner_text: Option<webapi_html::doors::ReadInnerText>,
    /// Window area doors (`webapi_window::doors`): CSSOM View's Window
    /// branch reads the layout viewport and writes programmatic scrolls.
    pub read_viewport_scroll: Option<webapi_window::doors::ReadViewportScroll>,
    /// Programmatic viewport scrolls retain their behavior so Page can route
    /// smooth requests through the translated Chromium animation curve.
    pub write_viewport_scroll: Option<webapi_window::doors::WriteViewportScroll>,
    /// The DOM area's geometry doors (`webapi_dom::doors`): Page runs
    /// UpdateStyleAndLayoutForNode and answers with foundation values.
    pub read_geometry: Option<webapi_dom::doors::ReadElementGeometry>,
    pub write_scroll: Option<webapi_dom::doors::WriteElementScroll>,
    /// The Document's observer targets and IntersectionObserver
    /// environment (`webapi_dom::observers`), bound to the Window store's
    /// observer state.
    pub observer_targets: Option<Rc<dyn webapi_dom::doors::ObserverTargets>>,
    /// Document.fonts reflects the connected resource loader instead of a
    /// JavaScript-only readiness guess. True means at least one selected face
    /// still has transport or decode work.
    pub read_font_loading: Option<webapi_css::doors::ReadFontLoading>,
}

// The standalone Event clock lives in the events area (crate
// `webapi_events`).
pub(super) use webapi_events::event_clock::StandaloneEventClock;

/// The realm's doors and its Event wrappers (`RealmEvents`, whose fields
/// and methods this record derefs to).
pub(super) struct DOMServices {
    pub(super) host: DOMBindingsHost,
    pub(super) realm: webapi_events::realm_events::RealmEvents,
}
impl DOMServices {
    pub fn new(host: DOMBindingsHost) -> Self {
        Self {
            host,
            realm: Default::default(),
        }
    }
}
impl std::ops::Deref for DOMServices {
    type Target = webapi_events::realm_events::RealmEvents;
    fn deref(&self) -> &Self::Target {
        &self.realm
    }
}
impl std::ops::DerefMut for DOMServices {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.realm
    }
}
pub(super) use webapi_events::bound_events::BoundEvents;
