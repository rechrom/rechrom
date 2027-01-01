//! Retained source-side DragController state.
//! Chromium core/page/drag_controller.h:154-166, .cc:1507-1515.
use super::drag_image_frame::DragImageFrame;
use super::drag_state::{DragSourceAction, DragState};
use style_values::{EUserDrag};
use interaction_event_dispatch::core::clipboard::data_transfer::{
    DataTransfer, DataTransferAccessPolicy, DragDataObject, DragImageBitmap, DragOperation,
    WebDragData,
};
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets;
use interaction_editing::core::editing::local_frame_selection::PageFrameSelection;
use dom::persistent_document::DOMImageResourceContent;
use interaction_input::public::common::input::{
    web_mouse_event::WebMouseEvent, web_pointer_properties::PointF,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

// Source: drag_controller.cc:1023-1031.
fn MaxDragImageSize(device_scale: f32, max_size_dip: u32) -> (f32, f32) {
    let max = (max_size_dip as f32 * device_scale).floor();
    (max, max)
}

// Source: drag_controller.cc:1077-1079. The clamping algorithm belongs to
// DragImage; this controller supplies the platform-specific maximum size.
pub fn ClampedImageScale(
    image: (u32, u32),
    element: (i32, i32),
    device_scale: f32,
    max_size_dip: u32,
) -> (f32, f32) {
    super::drag_image::ClampedImageScaleForSize(image, element, MaxDragImageSize(device_scale, max_size_dip))
}

// Source: drag_controller.cc:1085-1102.
pub fn DragRectForImage(
    size: Option<(u32, u32)>,
    origin: (i32, i32),
    image_origin: (i32, i32),
    element: (i32, i32),
) -> gfx::Rect {
    let Some(size) = size else {
        return gfx::Rect::new(gfx::Point::new(origin.0, origin.1), gfx::Size::default());
    };
    let scale = size.0 as f32 / element.0 as f32;
    gfx::Rect::new(
        gfx::Point::new(
            origin.0 + ((image_origin.0 - origin.0) as f32 * scale).round() as i32,
            origin.1 + ((image_origin.1 - origin.1) as f32 * scale).round() as i32,
        ),
        gfx::Size::new(size.0 as i32, size.1 as i32),
    )
}

#[derive(Default)]
pub struct DragController {
    preferences: interaction_input::host::input_preferences::DragPreferences,
    drag_state: RefCell<Option<Rc<DragState>>>,
    drag_initiator: RefCell<Option<Rc<dom::persistent_document::SecurityOrigin>>>,
    drag_pointer_id: Cell<Option<i32>>,
    prepared_overlay: RefCell<Option<DragOverlay>>,
    target_data: RefCell<Option<Rc<DragDataObject>>>,
    target_operations: Cell<u32>,
    document_is_handling_drag: Cell<bool>,
    document_under_mouse: Cell<Option<dom::Node>>,
    file_input_under_mouse: RefCell<Option<EventTargetRef>>,
    drag_caret: RefCell<Option<Rc<DragCaret>>>,
    /// The ExecutionContextLifecycleObserver context (drag_controller.h):
    /// the Document of the frame whose drag transaction last ran, by its
    /// frame's key. Its destruction runs ContextDestroyed.
    execution_context: Cell<Option<usize>>,
}
impl DragController {
    pub fn new(preferences: interaction_input::host::input_preferences::DragPreferences) -> Self {
        Self { preferences, ..Self::default() }
    }

    /// ExecutionContextLifecycleObserver::SetExecutionContext: the drag
    /// transaction of the frame `context` now runs over this controller.
    pub fn SetExecutionContext(&self, context: usize) {
        self.execution_context.set(Some(context));
    }
    /// Whether this controller observes the Document of frame `context`.
    pub fn ObservesExecutionContext(&self, context: usize) -> bool {
        self.execution_context.get() == Some(context)
    }
    // Hover and external drops query the source without starting a drag.
    // Clone only the identities the caller needs across DOM callbacks.
    pub fn HasDragSource(&self) -> bool {
        self.drag_state.borrow().as_ref().is_some_and(|state| state.drag_src.borrow().is_some())
    }

    pub fn DragSource(&self) -> Option<EventTargetRef> {
        self.drag_state.borrow().as_ref()?.drag_src.borrow().clone()
    }

    pub fn SetDragSource(&self, source: Option<&EventTargetRef>) {
        if source.is_some() || self.drag_state.borrow().is_some() {
            self.GetDragState().drag_src.replace(source.cloned());
        }
    }

    pub fn DataTransfer(&self) -> Option<Rc<DataTransfer>> {
        self.drag_state.borrow().as_ref()?.drag_data_transfer.borrow().clone()
    }

    pub fn SetDataTransfer(&self, transfer: &Rc<DataTransfer>) {
        self.GetDragState().drag_data_transfer.replace(Some(transfer.clone()));
    }

    pub fn DragTypeIsSelection(&self) -> bool {
        self.drag_state.borrow().as_ref().is_some_and(|state| {
            state.drag_type.get() == DragSourceAction::Selection
        })
    }

    // Source: drag_controller.cc:1507-1511. A source transaction pins this
    // state even if script destroys its execution context during dispatch.
    fn GetDragState(&self) -> Rc<DragState> {
        self.drag_state
            .borrow_mut()
            .get_or_insert_with(|| Rc::new(DragState::default()))
            .clone()
    }
    // Source: drag_controller.cc:1513-1515.
    pub fn ContextDestroyed(&self) {
        self.target_data.borrow_mut().take();
        self.file_input_under_mouse.borrow_mut().take();
        self.drag_caret.borrow_mut().take();
        self.document_is_handling_drag.set(false);
        self.document_under_mouse.set(None);
        self.drag_state.borrow_mut().take();
        self.drag_initiator.borrow_mut().take();
        self.drag_pointer_id.set(None);
        self.prepared_overlay.borrow_mut().take();
        self.execution_context.set(None);
    }
}

/// Immutable ChromeClient::StartDragging packet and its answer, defined in the
/// output leaf so the upward ChromeClient (next to FrameView) names them.
pub use interaction_output::core::page::system_drag::{SystemDragRequest, SystemDragSupport};
#[derive(Clone, Default)]
pub struct DragOverlay {
    pub image: Option<Arc<DragImageBitmap>>,
    pub rect: gfx::Rect,
}
/// A borrowed cursor over the actual LayoutObject parent chain. Anonymous and
/// pseudo objects preserve the source traversal; no DOM ancestor approximation
/// or second layout model is admitted here.
// Kept: Blink LayoutObject parent chain DragController::DraggableNode walks (drag_controller.cc), impl in interaction_event_handling (mouse_drag_layout).
pub trait DragLayoutCursor {
    fn NonPseudoNode(&self) -> Option<EventTargetRef>;
    fn Parent(&self) -> Option<Rc<dyn DragLayoutCursor>>;
    fn UserDrag(&self) -> EUserDrag;
    fn IsImage(&self) -> bool;
}

// Source: drag_controller.cc SelectTextInsteadOfDrag: a text node starts a
// selection instead of a drag when it is editable, or when no inclusive
// ancestor is a draggable HTMLElement and the node can start a selection.
fn SelectTextInsteadOfDrag(context: &dyn DragSourceContext, node: &EventTargetRef) -> bool {
    let document = context.GetDocument();
    let facts = document
        .ReadNode(node, |d, index| {
            if d.Node(index).Type() != dom::DOMNodeType::kText {
                return (false, false);
            }
            // Editable elements lose their draggability
            // (https://github.com/whatwg/html/issues/3114).
            if d.IsEditableForEditing(index) {
                return (true, false);
            }
            let mut current = Some(index);
            while let Some(index) = current {
                if d.IsHTMLElementDraggable(index) {
                    return (false, false);
                }
                current = d.Node(index).Parent();
            }
            (false, true)
        })
        .unwrap_or_default();
    facts.0 || (facts.1 && context.CanStartSelection(node))
}

// Source: drag_controller.cc DraggableNode / PopulateDragDataTransfer:
// IsA<HTMLAnchorElement>(node) && To<HTMLAnchorElement>(node)->IsLiveLink()
// (html_anchor_element.cc: an anchor with an href attribute).
fn IsLiveHTMLAnchor(document: &DomEventTargets, node: &EventTargetRef) -> bool {
    document
        .ReadNode(node, |d, index| {
            d.Node(index).IsHTMLElement("a") && d.Node(index).FindAttribute("href").is_some()
        })
        .unwrap_or(false)
}
/// The drag source frame (`src`) as Populate/Start read it
/// (drag_controller.cc:1282-1493). DragController itself reads the origin's
/// HitTestResult, serializes the source with CreateMarkup, determines the
/// drag overlay and starts the system drag through the Page's ChromeClient;
/// each leaf here ends its layout loan before the controller returns to
/// dispatch. DraggableNode reads the same source frame (formerly
/// `DraggableNodeContext`).
// Kept: Blink LocalFrame / EventHandler DragController's source side reaches (drag_controller.cc), impl in interaction_event_handling (mouse_drag_frame).
pub trait DragSourceContext {
    fn SelectionContains(&self, origin: PointF) -> bool;
    /// Node::GetLayoutObject() of one of the source frame Document's Nodes.
    fn LayoutObject(&self, node: &EventTargetRef) -> Option<Rc<dyn DragLayoutCursor>>;
    /// Node::CanStartSelection() (node.cc), which reads the Node's
    /// LayoutObject and its ancestors' user-select.
    fn CanStartSelection(&self, node: &EventTargetRef) -> bool;
    fn LoadsImagesAutomatically(&self) -> bool;
    /// src->View() && src->ContentLayoutObject().
    fn HasViewAndContentLayout(&self) -> bool;
    fn GenerateOverlayBeforeDragStart(&self) -> bool;
    /// src->GetEventHandler().HitTestResultAtLocation(location) (read-only,
    /// event_handler.cc); None when the frame's hit test could not run (the
    /// failure is recorded for the input).
    fn HitTestResultAtLocation(&self, point: PointF) -> Option<DragHitTestResult>;
    /// frame_->GetDocument(): the source frame's live Document with its
    /// Nodes' EventTargets.
    fn GetDocument(&self) -> Rc<DomEventTargets>;
    /// frame_->Selection(): the source frame's FrameSelection.
    fn Selection(&self) -> Option<&PageFrameSelection>;
    fn MarkupExporter(&self) -> Option<&dyn interaction_editing::IMarkupExportEngine>;
    /// To<LayoutImage>(element.GetLayoutObject())->CachedImage(): the
    /// element's image resource, when its LayoutObject is a LayoutImage.
    fn CachedImage(&self, element: &EventTargetRef) -> Option<Rc<DOMImageResourceContent>>;
    /// LayoutObject::AbsoluteBoundingBoxRectIncludingDescendants of the
    /// source, in the root frame (drag_controller.cc:1361-1366).
    fn BoundingBoxIncludingDescendants(&self, source: &EventTargetRef) -> Option<gfx::Rect>;
    /// LocalFrameView::ConvertFromRootFrame(gfx::Point).
    fn ConvertFromRootFrame(&self, point: PointF) -> PointF;
    /// LocalFrameView::FrameToViewport(gfx::Point).
    fn FrameToViewport(&self, point: gfx::Point) -> gfx::Point;
    fn DragImageFrame(&self) -> Option<DragImageFrame>;
    /// None when the source frame no longer has a ChromeClient.
    fn StartDragging(&self, request: SystemDragRequest) -> Option<SystemDragSupport>;
    /// A source leaf that could not run fails the input.
    fn MissingSourceLeaf(&self, leaf: &'static str);
}

/// The HitTestResult DragController reads at the drag origin.
pub type DragHitTestResult =
    interaction_hit_testing::core::layout::hit_test_result::HitTestResult<'static, ()>;

/// KURL::GetString() of a HitTestResult URL.
fn UrlString(url: interaction_hit_testing::core::dom::node::Url) -> Option<String> {
    url.map(|url| url.GetString().to_owned())
}
impl DragController {
    // Chromium drag_controller.cc:891-972. Selection priority and delayed
    // resolution are source policy, not a DOM/style adapter heuristic.
    pub fn DraggableNode(
        &self,
        context: &dyn DragSourceContext,
        start: &EventTargetRef,
        origin: PointF,
        delayed: bool,
    ) -> Option<EventTargetRef> {
        let state = self.GetDragState();
        let selected = context.SelectionContains(origin);
        state.drag_type.set(if selected {
            DragSourceAction::Selection
        } else {
            DragSourceAction::None
        });
        if selected && !delayed {
            return Some(start.clone());
        }
        let document = context.GetDocument();
        let mut layout = context.LayoutObject(start);
        let mut candidate = None;
        while let Some(current) = layout {
            layout = current.Parent();
            let Some(node) = current.NonPseudoNode() else {
                continue;
            };
            if !selected && SelectTextInsteadOfDrag(context, &node) {
                return None;
            }
            if !document.IsElement(&node) || current.UserDrag() == EUserDrag::kNone {
                continue;
            }
            if current.IsImage() && context.LoadsImagesAutomatically() {
                state.drag_type.set(DragSourceAction::Image);
                return Some(node);
            }
            let action = if current.UserDrag() == EUserDrag::kElement {
                DragSourceAction::DHTML
            } else if IsLiveHTMLAnchor(&document, &node) {
                DragSourceAction::Link
            } else {
                continue;
            };
            candidate = Some((node, action));
            break;
        }
        let (node, action) = candidate?;
        if selected {
            Some(start.clone())
        } else {
            state.drag_type.set(action);
            Some(node)
        }
    }
    // Chromium drag_controller.cc:1282-1383. This runs before dragstart, with
    // the same writable DataTransfer later exposed to that event listener.
    pub fn PopulateDragDataTransfer(
        &self,
        context: &dyn DragSourceContext,
        origin: PointF,
        current: PointF,
    ) -> bool {
        let state = self.GetDragState();
        let source = state.drag_src.borrow().clone();
        let transfer = state.drag_data_transfer.borrow().clone();
        let (Some(source), Some(transfer)) = (source, transfer) else {
            return false;
        };
        if !context.HasViewAndContentLayout() {
            return false;
        }
        if context.GenerateOverlayBeforeDragStart() {
            self.prepared_overlay.borrow_mut().take();
        }
        // HitTestLocation location(drag_origin); HitTestResult
        // hit_test_result = src->GetEventHandler().HitTestResultAtLocation(
        // location) (drag_controller.cc:1295-1297).
        let Some(hit) = context.HitTestResultAtLocation(origin) else {
            return false;
        };
        if !Self::SourceContainsHit(context, &source, &hit) {
            return false;
        }
        let link_url = UrlString(hit.AbsoluteLinkURL()).filter(|url| !url.is_empty());
        let image_url = UrlString(hit.AbsoluteImageURL());
        if IsLiveHTMLAnchor(&context.GetDocument(), &source) && link_url.is_some() {
            Self::WriteURL(context, &transfer, &source, &hit);
        }
        match state.drag_type.get() {
            DragSourceAction::Selection => {
                let Some(selection) = context.Selection() else { return false };
                self.WriteSelection(context, selection, &transfer);
            }
            DragSourceAction::Image => {
                if image_url.is_none()
                    || (context.GenerateOverlayBeforeDragStart()
                        && !Self::CanDragImage(context, &source))
                {
                    return false;
                }
                if !Self::PrepareDataTransferForImageDrag(context, &transfer, &source, &hit) {
                    return false;
                }
            }
            DragSourceAction::Link => {
                if link_url.is_none() {
                    return false;
                }
            }
            DragSourceAction::DHTML => {
                let Some(rect) = context.BoundingBoxIncludingDescendants(&source) else {
                    return false;
                };
                transfer.SetDragImageElement(
                    source,
                    (origin.x() as i32 - rect.x(), origin.y() as i32 - rect.y()),
                );
            }
            DragSourceAction::None => return false,
        }
        if context.GenerateOverlayBeforeDragStart() {
            if state.drag_type.get() == DragSourceAction::Link {
                if let Some(selection) = context.Selection() {
                    selection.SelectEnclosingAnchorIfContentEditable();
                }
            }
            self.prepared_overlay.replace(Some(Self::DetermineDragOverlay(
                context, &state, &hit, origin, current,
            )));
        }
        true
    }
    // Chromium drag_controller.cc:1386-1493. A platform with no drag service
    // reports Unsupported; it never fabricates an active native drag session,
    // and the drag ends as soon as it starts (see below).
    pub fn StartDrag(
        &self,
        context: &dyn DragSourceContext,
        event: &WebMouseEvent,
        origin: PointF,
    ) -> bool {
        if !context.HasViewAndContentLayout() {
            return false;
        }
        let state = self.GetDragState();
        let source = state.drag_src.borrow().clone();
        let transfer = state.drag_data_transfer.borrow().clone();
        let (Some(source), Some(transfer)) = (source, transfer) else {
            return false;
        };
        if state.drag_type.get() == DragSourceAction::None {
            return false;
        }
        let current = context.ConvertFromRootFrame(event.PositionInRootFrame());
        // The origin's hit (drag_controller.cc:1404-1407), read again here
        // because dragstart listeners ran since PopulateDragDataTransfer.
        let hit = context.HitTestResultAtLocation(origin);
        let mut overlay = if context.GenerateOverlayBeforeDragStart() {
            let Some(overlay) = self.prepared_overlay.borrow().clone() else {
                return false;
            };
            overlay
        } else {
            let Some(hit) = hit.as_ref() else {
                return false;
            };
            if !Self::SourceContainsHit(context, &source, hit) {
                return false;
            }
            match state.drag_type.get() {
                DragSourceAction::Image
                    if UrlString(hit.AbsoluteImageURL()).is_none()
                        || !Self::CanDragImage(context, &source) =>
                {
                    return false
                }
                DragSourceAction::Link => {
                    if UrlString(hit.AbsoluteLinkURL()).filter(|url| !url.is_empty()).is_none()
                    {
                        return false;
                    }
                    if let Some(selection) = context.Selection() {
                        selection.SelectEnclosingAnchorIfContentEditable();
                    }
                }
                _ => {}
            }
            Self::DetermineDragOverlay(context, &state, hit, origin, current)
        };
        if context.GenerateOverlayBeforeDragStart() {
            if let Some(custom) =
                Self::DataTransferImageOverlay(context, &state, hit.as_ref(), origin, current)
            {
                overlay = custom;
            }
        }
        let initiation = if state.drag_type.get() == DragSourceAction::Link {
            current
        } else {
            origin
        };
        let event_pos = context.FrameToViewport(gfx::Point::new(
            initiation.x() as i32,
            initiation.y() as i32,
        ));
        let image_pos = context.FrameToViewport(overlay.rect.origin());
        // DataTransfer::GetDataObject()->ToWebDragData() (DoSystemDrag,
        // drag_controller.cc:1474-1480).
        let mut data = transfer.GetDataObject().ToWebDragData(None);
        if data.source_effect_allowed.is_none() {
            data.source_effect_allowed = Some(transfer.effectAllowed());
        }
        let request = SystemDragRequest {
            data,
            source_operations: transfer.SourceOperation(),
            image: overlay.image.clone(),
            cursor_offset: (event_pos.x() - image_pos.x(), event_pos.y() - image_pos.y()),
            drag_object_rect: overlay.rect,
            pointer_id: event.pointer_properties.id,
        };
        // Publish the source state before entering the host, which may reenter.
        let origin = context.GetDocument().ReadDocument(|d| d.SecurityContext().Origin().clone());
        self.drag_initiator.replace(Some(origin));
        self.drag_pointer_id.set(Some(event.pointer_properties.id));
        self.prepared_overlay.replace(Some(overlay));
        // frame->GetPage()->GetChromeClient().StartDragging(...).
        let support = match context.StartDragging(request) {
            Some(support) => support,
            None => {
                context.MissingSourceLeaf("ChromeClient::StartDragging");
                SystemDragSupport::Unsupported
            }
        };
        // DoSystemDrag is fire-and-forget and StartDrag returns true
        // (drag_controller.cc:1449-1451): the drag has started as far as the
        // source is concerned, so MouseEventManager::HandleDrag invalidates the
        // click and cancels the pointer. A host with no drag session ends the
        // drag at once: WebFrameWidgetImpl::StartDragging with drag and drop
        // disabled, or RenderWidgetHostImpl::StartDragging without a view,
        // runs DragSourceSystemDragEnded (web_frame_widget_impl.cc:1482-1486,
        // render_widget_host_impl.cc:3130-3135) → DragController::DragEnded,
        // without a DragSourceEndedAt, so no dragend is dispatched.
        if support == SystemDragSupport::Unsupported {
            self.DragEnded();
        }
        true
    }
    pub fn DidInitiateDrag(&self) -> bool {
        self.drag_initiator.borrow().is_some()
    }
    pub fn DragPointerId(&self) -> Option<i32> {
        self.drag_pointer_id.get()
    }
    // Source DragEnded clears these owners; MouseEventManager separately
    // dispatches dragend and numbs the original shared DataTransfer.
    pub fn DragEnded(&self) {
        self.drag_caret.borrow_mut().take();
        self.drag_initiator.borrow_mut().take();
        self.drag_pointer_id.set(None);
        self.prepared_overlay.borrow_mut().take();
    }
}

impl DragController {
    // state.drag_src_->IsShadowIncludingInclusiveAncestorOf(
    // *hit_test_result.InnerNode()) (drag_controller.cc:1298-1305).
    fn SourceContainsHit(
        context: &dyn DragSourceContext,
        source: &EventTargetRef,
        hit: &DragHitTestResult,
    ) -> bool {
        let document = context.GetDocument();
        hit.InnerNode()
            .map(|node| node.Id())
            .and_then(|id| document.ResolveTarget(id))
            .is_some_and(|node| document.IsShadowIncludingInclusiveAncestorOf(source, &node))
    }
    // drag_controller.cc:1319-1324: DataTransfer::WriteURL(node, link_url,
    // hit_test_result.TextContent().SimplifyWhiteSpace()) with the node's
    // CreateMarkup(node, kIncludeNode, kResolveAllURLs).
    fn WriteURL(
        context: &dyn DragSourceContext,
        transfer: &DataTransfer,
        source: &EventTargetRef,
        hit: &DragHitTestResult,
    ) {
        let Some(url) = hit.AbsoluteLinkURL() else {
            return;
        };
        let Some(markup) = Self::CreateMarkup(context, source, "CreateMarkup drag source serialization")
        else {
            return;
        };
        let title = foundation::String::from(hit.TextContent()).SimplifyWhiteSpace();
        transfer.WriteURLUTF16(url.GetString(), &title.Utf8(), &markup);
    }
    // CreateMarkup(node, kIncludeNode, kResolveAllURLs) (markup_accumulator.cc)
    // of one of the source Document's Nodes.
    fn CreateMarkup(
        context: &dyn DragSourceContext,
        node: &EventTargetRef,
        leaf: &'static str,
    ) -> Option<Vec<u16>> {
        let document = context.GetDocument();
        let id = interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node)?;
        use interaction_editing::core::editing::serializers::markup_export::ResolveUrls;
        let exporter = context.MarkupExporter()?;
        let markup = document.ReadDocument(|native| {
            let node = native.FindNodeById(id)?;
            Some(exporter.SerializeNode(&interaction_editing::MarkupNodeContext {
                document: native,
                node,
                resolve_urls: ResolveUrls::All,
            }))
        });
        if markup.is_none() {
            context.MissingSourceLeaf(leaf);
        }
        markup
    }
    // drag_controller.cc:1326-1336: DataTransfer::WriteSelection(
    // src->Selection()) (data_transfer.cc): the selected text for the
    // clipboard, and its HTML unless the selection is in a text control.
    fn WriteSelection(
        &self,
        context: &dyn DragSourceContext,
        frame: &PageFrameSelection,
        transfer: &DataTransfer,
    ) {
        frame.PrepareEditing();
        let Some(selection) = frame.Current() else {
            return;
        };
        let Some(text) = frame.SelectedTextForClipboard(selection, false) else {
            context.MissingSourceLeaf("FrameSelection::SelectedTextForClipboard native query");
            return;
        };
        let document = context.GetDocument();
        let (in_control, base) = document.ReadDocument(|d| {
            (
                interaction_editing::core::editing::editing_position_context::EnclosingTextControlForSelectionForFocus(d, Some(selection)).is_some(),
                d.DocumentURL().to_owned(),
            )
        });
        let html = if in_control {
            None
        } else if let Some(exporter) = context.MarkupExporter() {
            match frame.SelectedHtmlForClipboard(exporter) {
                Ok(html) => Some(html),
                Err(_) => {
                    context.MissingSourceLeaf("FrameSelection::SelectedHtmlForClipboard drag");
                    return;
                }
            }
        } else {
            None
        };
        transfer.WriteSelectionUTF16(
            html.as_deref().map(|html| (html, base.as_str())),
            &text,
            self.preferences.selection_crlf,
        );
    }
    // Source: drag_controller.cc:1033-1050 (CanDragImage). The filename
    // extension Blink DCHECKs is required here as the early detection of a
    // drop that could not name the file.
    fn CanDragImage(context: &dyn DragSourceContext, element: &EventTargetRef) -> bool {
        context.CachedImage(element).is_some_and(|content| {
            !content.ErrorOccurred()
                && content.HasImage()
                && content
                    .ResourceBuffer()
                    .is_some_and(|buffer| !buffer.bytes.is_empty())
                && content
                    .FilenameExtension()
                    .is_some_and(|extension| !extension.is_empty())
        })
    }
    // Source: drag_controller.cc:975-992 (PrepareDataTransferForImageDrag):
    // a richly editable image is selected in the source frame before the
    // DataTransfer declares it.
    fn PrepareDataTransferForImageDrag(
        context: &dyn DragSourceContext,
        transfer: &DataTransfer,
        element: &EventTargetRef,
        hit: &DragHitTestResult,
    ) -> bool {
        let document = context.GetDocument();
        let richly = interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(element).filter(|_| {
            document
                .ReadNode(element, |d, index| {
                    dom_values::editable::IsRichlyEditable(
                        &dom::persistent_document::DOMEditableFacts(d),
                        d.Node(index).Id(),
                        Default::default(),
                    )
                })
                .unwrap_or(false)
        });
        if let Some(node) = richly {
            if let Some(selection) = context.Selection() {
                selection.SelectNode(node);
            }
        }
        Self::DeclareAndWriteDragImage(context, transfer, element, hit)
    }
    // DataTransfer::DeclareAndWriteDragImage(node, link_url, image_url,
    // hit_test_result.AltDisplayString()) (drag_controller.cc:991,
    // data_transfer.cc): the image's markup, URL, title and, when its
    // resource is loaded, the image file.
    fn DeclareAndWriteDragImage(
        context: &dyn DragSourceContext,
        transfer: &DataTransfer,
        element: &EventTargetRef,
        hit: &DragHitTestResult,
    ) -> bool {
        let Some(image) = hit.AbsoluteImageURL() else {
            return false;
        };
        let Some(markup) = Self::CreateMarkup(context, element, "CreateMarkup image drag serialization")
        else {
            return false;
        };
        let file = context.CachedImage(element).and_then(|content| {
            if content.ErrorOccurred() || !content.HasImage() {
                return None;
            }
            let buffer = content.ResourceBuffer()?;
            let extension = content.FilenameExtension()?;
            Some(
                interaction_event_dispatch::core::clipboard::data_transfer::DragDataFile::FromImageResource(
                    // A drag file can outlive the resource and its Page.
                    std::sync::Arc::from(&buffer.bytes[..]),
                    content.Metadata().is_some_and(|m| m.is_cors_same_origin),
                    image.GetString().to_owned(),
                    extension.to_owned(),
                    buffer.content_disposition.clone(),
                ),
            )
        });
        let link = hit.AbsoluteLinkURL();
        let title = hit.AltDisplayString().unwrap_or_default();
        transfer.DeclareAndWriteDragImageUTF16(
            link.as_ref().map(|url| url.GetString()),
            image.GetString(),
            &title,
            &markup,
            file,
        );
        true
    }
    // The drag image and its rect in the source frame (drag_controller.cc
    // StartDrag:1410-1460): the selection's image, the image element's
    // DragImageForImage, or DragImageForLink positioned under the cursor.
    fn DetermineDragOverlay(
        context: &dyn DragSourceContext,
        state: &DragState,
        hit: &DragHitTestResult,
        origin: PointF,
        current: PointF,
    ) -> DragOverlay {
        if let Some(overlay) = Self::DataTransferImageOverlay(context, state, Some(hit), origin, current) {
            return overlay;
        }
        let Some(frame) = context.DragImageFrame() else {
            context.MissingSourceLeaf("ChromeClient drag image");
            return DragOverlay::default();
        };
        let result = match state.drag_type.get() {
            // LocalFrame::DragImageForSelection.
            DragSourceAction::Selection => frame.DragImageForSelection(),
            // DragImageForImage(element, ..., image_rect).
            DragSourceAction::Image => (|| {
                let rect = hit.ImageRect();
                let source = state.drag_src.borrow().clone();
                let image = match source.as_ref().and_then(|source| interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(source)) {
                    Some(id) => frame.DragImageForImage(id, (rect.width(), rect.height()))?,
                    None => None,
                };
                let bounds = super::drag_image::DragRectForImage(
                    image.as_ref().map(|image| (image.width, image.height)),
                    (origin.x() as i32, origin.y() as i32),
                    (rect.x(), rect.y()),
                    (rect.width(), rect.height()),
                );
                Ok(DragOverlay { image, rect: bounds })
            })(),
            // DragImageForLink(link_url, hit_test_result.TextContent(),
            // device_scale_factor), centered horizontally under the cursor
            // (drag_controller.cc:1440-1455).
            DragSourceAction::Link => (|| {
                let Some(url) = hit.AbsoluteLinkURL() else {
                    return Ok(DragOverlay::default());
                };
                let image = frame.DragImageForLink(
                    url.GetString(),
                    &hit.TextContent().encode_utf16().collect::<Vec<_>>(),
                )?;
                let scale = frame.DeviceScaleFactor().unwrap_or(1.);
                let rect = image
                    .as_ref()
                    .map(|image| {
                        gfx::Rect::new(
                            gfx::Point::new(
                                (current.x() - image.width as f32 / (2. * scale)).round() as i32,
                                (current.y() - 2. / scale).round() as i32,
                            ),
                            gfx::Size::new(image.width as i32, image.height as i32),
                        )
                    })
                    .unwrap_or_else(|| {
                        gfx::Rect::new(
                            gfx::Point::new(current.x() as i32, current.y() as i32),
                            gfx::Size::default(),
                        )
                    });
                Ok(DragOverlay { image, rect })
            })(),
            _ => Ok(DragOverlay::default()),
        };
        result.unwrap_or_else(|_: std::io::Error| {
            context.MissingSourceLeaf("ChromeClient drag image painting");
            DragOverlay::default()
        })
    }
    // DataTransfer::CreateDragImage (data_transfer.cc): the setDragImage
    // element's or resource's image, placed at its offset from the drag
    // point (the cursor for a link, else the drag origin).
    fn DataTransferImageOverlay(
        context: &dyn DragSourceContext,
        state: &DragState,
        hit: Option<&DragHitTestResult>,
        origin: PointF,
        current: PointF,
    ) -> Option<DragOverlay> {
        use interaction_event_dispatch::core::clipboard::data_transfer::DragImageSource;
        let custom = state.drag_data_transfer.borrow().clone()?.DragImage()?;
        let frame = context.DragImageFrame();
        let image = match custom.source {
            DragImageSource::Node(node) => {
                let id = interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(&node)?;
                let Some(frame) = frame.as_ref() else {
                    context.MissingSourceLeaf("ChromeClient drag image");
                    return None;
                };
                frame.NodeImage(id).unwrap_or_else(|_| {
                    context.MissingSourceLeaf("ChromeClient drag image painting");
                    None
                })
            }
            DragImageSource::Resource(resource) => resource.BitmapScaled(
                frame
                    .as_ref()
                    .and_then(|frame| frame.DeviceScaleFactor())
                    .unwrap_or(1.),
            ),
        }?;
        let over_link = hit
            .and_then(|hit| UrlString(hit.AbsoluteLinkURL()))
            .is_some_and(|url| !url.is_empty());
        let point = if over_link { current } else { origin };
        let rect = gfx::Rect::new(
            gfx::Point::new(
                point.x() as i32 - custom.location.0,
                point.y() as i32 - custom.location.1,
            ),
            gfx::Size::new(image.width as i32, image.height as i32),
        );
        Some(DragOverlay {
            image: Some(image),
            rect,
        })
    }
}

mod target;
pub use target::*;
