//! Door injection of the host-object namespace host: the Page's callback
//! types (`DOMBindingsHost`) the facade carries to the areas, and the
//! realm services record that holds them next to the realm's Event
//! wrappers (`webapi_events::realm_events::RealmEvents`).
use super::*;
use javascript::javascript_runtime::JavaScriptHostRuntime;

// The HTML area's doors over the frame's Interaction (Blink core/html: the
// CloseWatcher stack and FormData construction; `webapi_html::doors`),
// built from the Window's bound Interaction.
pub use webapi_html::doors::{CloseWatcherHost, FormDataConstructor};

// The DOM area's editing doors (Blink core/editing: execCommand and the
// FrameSelection behind DOMSelection; `webapi_dom::doors`), built from the
// Window's bound Interaction.
pub use webapi_dom::doors::DOMSelectionHost;

pub use webapi_html::text_control_selection::TextControlSelectionHost;

pub type DOMEventTargetResolver = Rc<
    dyn Fn(HostObjectId) -> Option<interaction::events::EventTargetRef>,
>;
/// Resolve the receiver of a native Window operation through the Agent's
/// live Window registry and the calling Document's access check.
pub type WindowOperationReceiver = Rc<
    dyn Fn(
        &HostValue,
        &mut dyn JavaScriptHostRuntime,
    ) -> Option<(JavaScriptRealm, Rc<RefCell<crate::realm_global::WindowJavaScriptBindings>>)>,
>;
/// Resolve the EventTarget's current Window realm only if the generated
/// method's realm can access it (js_based_event_listener.cc:119-147).
pub type EventTargetRealm = Rc<dyn Fn(&mut dyn JavaScriptHostRuntime) -> Option<JavaScriptRealm>>;
pub type DOMWindowViewConverter = Rc<
    dyn Fn(
        &HostValue,
        &mut dyn JavaScriptHostRuntime,
    ) -> Option<interaction::events::AbstractViewRef>,
>;
pub type DOMWindowViewProjector = Rc<
    dyn Fn(&interaction::events::AbstractViewRef) -> Option<HostValue>,
>;

/// The browsing-context projections of HTMLFrameOwnerElement (of the owner
/// element named by id) and of the Window's own frame (DOMWindow::closed /
/// length / openerForBindings / parent / top / AnonymousIndexedGetter,
/// dom_window.cc:305-315, 347-362, 408-427, 462-472;
/// LocalDOMWindow::frameElement, local_dom_window.cc:1482-1488; the id is
/// unused). The host resolves these from its resident Frame tree, including
/// current security origin; bindings never create a second Page or infer a
/// document from ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameProperty {
    ContentWindow,
    ContentDocument,
    DefaultView,
    Parent,
    Top,
    FrameElement,
    /// LocalDOMWindow::name (local_dom_window.cc:1886-1892).
    Name,
    /// DOMWindow::closed: a Boolean.
    Closed,
    /// DOMWindow::length (Tree().ScopedChildCount()): a Number.
    Length,
    /// DOMWindow::openerForBindings: the opener's Window, or null.
    Opener,
    /// DOMWindow::AnonymousIndexedGetter(index) (Tree().ScopedChild(index)):
    /// the child's Window, or an unhandled answer past the last child (the
    /// global has no such own property).
    Child(u32),
}
pub type FramePropertyGetter =
    Rc<dyn Fn(HostObjectId, FrameProperty, &mut dyn JavaScriptHostRuntime) -> HostResult>;
/// FrameTree::ScopedChild(name) of the Window's frame (frame_tree.cc), as
/// WindowProperties::AnonymousNamedGetter (window_properties.cc) asks it
/// first: the child browsing context whose name is `name`, as its
/// WindowProxy in this Window's realm. None when no child frame has that
/// name. The host resolves it from its resident Frame tree.
pub type NamedChildFrameGetter =
    Rc<dyn Fn(&str, &mut dyn JavaScriptHostRuntime) -> Option<HostResult>>;

/// The incumbent Window of a DOMWindow::postMessage call on this Window
/// (dom_window.cc:441-459, IncumbentDOMWindow), which DoPostMessage records
/// as posted_message->source_origin and ->source (dom_window.cc:1116-1123).
/// The host resolves it from its resident Frame tree: the frame whose
/// current Window's realm is the call's incumbent realm.
#[derive(Clone)]
pub struct PostMessageSource {
    /// The incumbent Window's SecurityOrigin (source->GetSecurityOrigin()).
    pub origin: Rc<dom::persistent_document::SecurityOrigin>,
    /// The incumbent Window as a script value of this Window's realm (the
    /// WindowProxy V8 returns for MessageEvent::source: the Window's own
    /// global when this Window may access it, its access-checked proxy
    /// otherwise), read when this Window dispatches the event.
    pub window: Rc<dyn Fn(&mut dyn JavaScriptHostRuntime) -> HostResult>,
}
/// Resolves the incumbent Window of the host call in progress on
/// `runtime`; None when the incumbent realm is no frame's current Window.
pub type ReadPostMessageSource =
    Rc<dyn Fn(&mut dyn JavaScriptHostRuntime) -> Option<PostMessageSource>>;

/// The frame's clipboard as the async Clipboard API's ClipboardPromise
/// (modules/clipboard/clipboard_promise.cc) reaches it: LocalFrame::
/// GetSystemClipboard and the frame's ContentSettingsClient /
/// permission-service answer for clipboard read and write.
// Kept: embedder service (LocalFrame's SystemClipboard), impl in browser.
pub trait SystemClipboardHost {
    /// ClipboardPromise::ValidatePreconditions's permission step
    /// (clipboard_promise.cc:710-783): ContentSettingsClient::
    /// AllowReadFromClipboard / AllowWriteToClipboard, else the permission
    /// service's answer (`has_transient_user_activation`: the
    /// has_user_gesture of the permission descriptor).
    fn PermissionGranted(&self, write: bool, has_transient_user_activation: bool) -> bool;
    /// SystemClipboard::ReadPlainText(kStandard); None when the frame has no
    /// SystemClipboard (ClipboardPromise::GetSystemClipboardOrReject).
    fn ReadPlainText(&self) -> Option<String>;
    /// SystemClipboard::WritePlainText + CommitWrite.
    fn WritePlainText(&self, text: &str) -> bool;
    /// ClipboardPromise's committed write of one ClipboardItem: Systemclipboard::
    /// WritePlainText / WriteHTML(markup, url) / WriteSvg for each written
    /// representation, then CommitWrite (clipboard_promise.cc:555-611).
    fn WriteRepresentations(&self, representations: &ClipboardRepresentations) -> bool;
    /// The frame Document's URL (LocalFrame::GetDocument()->Url(), the
    /// HTML writer's base and source URL).
    fn DocumentURL(&self) -> String;
    /// SystemClipboard::ReadAvailableTypes with ReadPlainText / ReadHTML /
    /// ReadSvg over the clipboard's current contents; None when the frame has
    /// no SystemClipboard.
    fn ReadRepresentations(&self) -> Option<ClipboardReadRepresentations>;
    /// ClipboardHtmlWriter / ClipboardSvgWriter serialize an inert document.
    fn CreateClipboardWriterMarkup(&self, text: &str, url: &str, svg: bool) -> Option<String>;
    /// CreateStrictlyProcessedMarkupWithContext(frame Document, markup,
    /// fragment_start, fragment_end, url, kIncludeNode, ResolveUrls::kAll), the
    /// ClipboardHtmlReader / ClipboardSvgReader sanitization; None when the
    /// markup does not stabilize.
    fn CreateStrictlyProcessedMarkup(&self, markup: &str, start: usize, end: usize, url: &str) -> Option<String>;
}

/// The clipboard's readable representations.
#[derive(Clone, Debug, Default)]
pub struct ClipboardReadRepresentations {
    pub plain_text: String,
    /// The markup, its source URL and fragment start / end (UTF-16 offsets).
    pub html: Option<(String, String, usize, usize)>,
    pub svg: Option<String>,
}

/// The representations one async-clipboard write commits.
#[derive(Clone, Debug, Default)]
pub struct ClipboardRepresentations {
    pub plain_text: Option<String>,
    /// The serialized markup and its source URL.
    pub html: Option<(String, String)>,
    pub svg: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DocumentFocusState {
    pub active_element: Option<HostObjectId>,
    pub has_focus: bool,
}

#[derive(Default)]
pub struct DOMBindingsHost {
    /// Supplied by WindowAgent for a Document already attached to a frame.
    pub form_validation: Option<interaction::forms::FormValidation>,
    /// Existing LocalFrame Window/proxy bindings supply cross-realm conversion
    /// and projection. No WebAPI-owned Window or Frame identity table is made.
    pub window_operation_receiver: Option<WindowOperationReceiver>,
    pub event_target_realm: Option<EventTargetRealm>,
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
                dyn interaction::clipboard::DragImageResource,
            >,
        >,
    >,
    /// Live page/frame focus projected for this original Document identity.
    pub read_document_focus: Option<Rc<dyn Fn(dom::Node) -> Option<DocumentFocusState>>>,
    /// Whether this Window still belongs to a visible Page.
    pub read_page_visibility: Option<Rc<dyn Fn() -> bool>>,
    pub read_frame: Option<FramePropertyGetter>,
    pub write_frame_name: Option<Rc<dyn Fn(Rc<[u16]>)>>,
    /// The Window's named child frames (`NamedChildFrameGetter`). None
    /// outside a Page: the Window has no child frames.
    pub read_named_child_frame: Option<NamedChildFrameGetter>,
    /// Window.postMessage's incumbent Window (`PostMessageSource`). None
    /// outside a Page: the Window is its own source.
    pub read_post_message_source: Option<ReadPostMessageSource>,
    /// navigator.clipboard's SystemClipboard (`SystemClipboardHost`). None
    /// outside a Page: read / readText / write / writeText reject.
    pub system_clipboard: Option<Rc<dyn SystemClipboardHost>>,
    /// Page supplies its clock domain. Standalone bindings use a real local
    /// monotonic host clock when no embedding override is supplied.
    pub event_clock: Option<Rc<dyn interaction::events::EventClock>>,
    /// Same Style source and the fetcher's read-only policy slot. Bindings only
    /// route the current Document/world; parser decisions remain inside Style.
    pub cssom_document: Option<(
        Rc<style::DocumentCSSOMSource>,
        weborigin::referrer_policy::ReferrerPolicyReadHandle,
    )>,
    /// The animation area's door (`webapi_animation::doors`): the
    /// Document's AnimationEngine.
    pub animation: Option<Rc<dyn webapi_animation::doors::AnimationHost>>,
    /// Modules selected by the embedding, shared by all frames.
    pub web_api: crate::WebApiFeatures,
    /// Window.localStorage's areas: the profile's LocalStorageImpl, shared
    /// by every Window of the process (Blink's StorageController::
    /// GetInstance, storage_controller.cc:44-51). None outside a Page: the
    /// Window keeps its own areas.
    pub local_storage: Option<std::sync::Arc<dom_storage::LocalStorageImpl>>,
    /// Window.sessionStorage's areas: the Page's session storage namespace
    /// (StorageNamespace::From(page), dom_window_storage.cc:134-136), shared
    /// by every frame of the Page and kept across its navigations. None
    /// outside a Page: the Window keeps its own areas.
    pub session_storage: Option<std::sync::Arc<dom_storage::SessionStorageNamespace>>,
    /// The Web Audio area's output devices (Platform::CreateAudioDevice):
    /// the embedder's audio output every AudioContext of the Window opens.
    /// None outside a Page: the null device (rendering on a timer, the
    /// samples discarded).
    pub audio_output: Option<std::sync::Arc<dyn webaudio::platform::AudioDeviceFactory>>,
    /// The Page's door for a video element's presented frames and layout
    /// changes (`webapi_html::doors::PresentVideoFrame`: the element's
    /// VideoFrameSubmitter and LayoutVideo update). None outside a Page:
    /// frames are dropped.
    pub present_video_frame: Option<webapi_html::doors::PresentVideoFrame>,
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
    pub read_grid_tracks: Option<webapi_css::doors::ReadGridTracks>,
    /// LocalDOMWindow::GetViewportSize after updating the mobile frame.
    pub read_viewport_size: Option<Box<dyn Fn() -> Option<(i32, i32)>>>,
    /// The outermost main frame's VisualViewport. Subframes use their own layout size.
    pub read_visual_viewport: Option<Box<dyn Fn() -> Option<VisualViewportGeometry>>>,
    /// getComputedStyle of a custom property: Style's computed `--name`.
    pub read_custom_property: Option<webapi_css::doors::ReadComputedCustomProperty>,
    /// HTMLElement.innerText's getter: the Page's ElementInnerTextCollector
    /// over the layout tree (`webapi_html::doors::ReadInnerText`).
    pub read_inner_text: Option<webapi_html::doors::ReadInnerText>,
    /// HTMLElement.offsetParent: the Page runs UpdateStyleAndLayoutForNode
    /// and answers LayoutObject::OffsetParent(this)
    /// (`webapi_html::doors::ReadOffsetParent`).
    pub read_offset_parent: Option<webapi_html::doors::ReadOffsetParent>,
    /// Window area doors (`webapi_window::doors`): CSSOM View's Window
    /// branch reads the layout viewport and writes programmatic scrolls.
    pub read_viewport_scroll: Option<webapi_window::doors::ReadViewportScroll>,
    /// Programmatic viewport scrolls retain their behavior so Page can route
    /// smooth requests through the translated Chromium animation curve.
    pub write_viewport_scroll: Option<webapi_window::doors::WriteViewportScroll>,
    /// The DOM area's geometry doors (`webapi_dom::doors`): Page runs
    /// UpdateStyleAndLayoutForNode and answers with foundation values.
    pub read_geometry: Option<webapi_dom::doors::ReadElementGeometry>,
    /// Range::getClientRects / BoundingRect: Page runs
    /// Document::UpdateStyleAndLayout and answers each source's quads.
    pub read_range_geometry: Option<webapi_dom::doors::ReadRangeGeometry>,
    pub write_scroll: Option<webapi_dom::doors::WriteElementScroll>,
    /// Element.scrollIntoView / scrollIntoViewIfNeeded: Page runs
    /// UpdateStyleAndLayoutForNode, then Layout's ScrollRectToVisible.
    pub scroll_into_view: Option<webapi_dom::doors::ScrollElementIntoView>,
    /// DocumentOrShadowRoot.elementFromPoint / elementsFromPoint: Page
    /// hit-tests the frame's LayoutView through Interaction.
    pub hit_test_point: Option<webapi_dom::doors::HitTestPoint>,
    /// Document.caretRangeFromPoint: Page hit-tests the frame's LayoutView
    /// and answers HitTestResult::GetPosition.
    pub caret_position_point: Option<webapi_dom::doors::CaretPositionPoint>,
    /// The Document's observer targets and IntersectionObserver
    /// environment (`webapi_dom::observers`), bound to the Window store's
    /// observer state.
    pub observer_targets: Option<Rc<dyn webapi_dom::doors::ObserverTargets>>,
    /// Document.fonts reflects the connected resource loader instead of a
    /// JavaScript-only readiness guess. True means at least one selected face
    /// still has transport or decode work.
    pub read_font_loading: Option<webapi_css::doors::ReadFontLoading>,
    /// FontFace / FontFaceSet's door to the Document's font resources and
    /// FontFaceCache (`webapi_css::doors::FontFaceHost`): face creation,
    /// descriptor parsing, loading and membership changes.
    pub font_faces: Option<Rc<dyn webapi_css::doors::FontFaceHost>>,
    /// LocalFrame::GetEventHandlerRegistry: the frame's EventHandlerRegistry,
    /// which EventTarget::AddedEventListener / RemovedEventListener update
    /// (core/dom/events/event_target.cc). Standalone bindings own one.
    pub event_handler_registry: Option<Rc<interaction::events::EventHandlerRegistryTargets>>,
    /// HTMLCanvasElement::GetCanvasRenderingContext's "2d" factory
    /// (CanvasRenderingContext2D::Factory, which modules/canvas registers):
    /// the Page builds it for the canvas element with DOM node id `u64`,
    /// over the Canvas2D host (fonts, `currentcolor`, drawElementImage
    /// geometry, DidDraw) and the raster backend. None outside a Page:
    /// getContext('2d') is then null.
    pub create_canvas_2d:
        Option<Rc<dyn Fn(u64) -> Option<canvas::canvas_2d::Canvas2DContextFactory>>>,
    /// OffscreenCanvas::GetCanvasRenderingContext's "2d" factory
    /// (OffscreenCanvasRenderingContext2D::Factory) for an OffscreenCanvas
    /// of this Window: the Page builds it over the Document's fonts and the
    /// raster backend; the argument is the placeholder canvas's DOM node id
    /// (transferControlToOffscreen), whose frame the Page then schedules on
    /// each draw. None outside a Page: getContext('2d') is then null.
    pub create_offscreen_canvas_2d: Option<webapi_canvas::CreateOffscreenCanvas2D>,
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
