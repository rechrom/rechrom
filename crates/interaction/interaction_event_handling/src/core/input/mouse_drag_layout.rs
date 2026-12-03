//! The drag source's LayoutObject reads (drag_controller.cc DraggableNode,
//! CanDragImage / PrepareDataTransferForImageDrag's
//! `To<LayoutImage>(node->GetLayoutObject())->CachedImage()`, and the DHTML
//! drag image's `AbsoluteBoundingBoxRectIncludingDescendants`), over the
//! frame's resident LayoutView lent for one call
//! ([`LocalFrameView::WithLayoutOutput`]) and the frame Document's Nodes.
//! Blink's DragController reads `node->GetLayoutObject()` directly; the
//! LayoutObject handle roots the original object and no geometry is copied.
use std::rc::Rc;

use crate::core::frame::local_frame_view::LocalFrameView;
use dom::persistent_document::DOMImageResourceContent;
use foundation::{gfx, EUserDrag};
use interaction_default::core::page::drag_controller::DragLayoutCursor;
use interaction_event_dispatch::core::dom::events::event::EventTargetRef;
use interaction_event_dispatch::core::dom::events::node_event_targets::DomEventTargets;
use layout::result::LayoutOutput;
use layout::queries::NativeMouseCoordinateLayout;

/// Runs `read` over the frame's resident LayoutView; None without one.
pub fn WithFrameLayout<T>(
    view: &dyn LocalFrameView,
    read: impl FnOnce(LayoutOutput<'_>) -> T,
) -> Option<T> {
    let mut read = Some(read);
    let mut result = None;
    view.WithLayoutOutput(&mut |layout| {
        if let Some(read) = read.take() {
            result = Some(read(layout));
        }
    });
    result
}

/// A LayoutObject of the frame Document, walked through its LayoutObject
/// parent chain (LayoutObject::Parent, NonPseudoNode, StyleRef().UserDrag(),
/// IsImage) by DragController::DraggableNode.
pub struct FrameDragLayoutObject {
    object: NativeMouseCoordinateLayout,
    document: Rc<DomEventTargets>,
}
impl DragLayoutCursor for FrameDragLayoutObject {
    fn NonPseudoNode(&self) -> Option<EventTargetRef> {
        self.document.ResolveTarget(self.object.NonPseudoNodeId()?)
    }
    fn Parent(&self) -> Option<Rc<dyn DragLayoutCursor>> {
        Some(Rc::new(Self {
            object: self.object.Parent()?,
            document: self.document.clone(),
        }))
    }
    fn UserDrag(&self) -> EUserDrag {
        self.object.UserDrag()
    }
    fn IsImage(&self) -> bool {
        self.object.IsImage()
    }
}

/// Node::GetLayoutObject() of one of the frame Document's Nodes.
pub fn DragLayoutObject(
    layout: LayoutOutput<'_>,
    document: &Rc<DomEventTargets>,
    node: &EventTargetRef,
) -> Option<Rc<dyn DragLayoutCursor>> {
    let object = layout.MouseCoordinateLayout(interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node)?)?;
    Some(Rc::new(FrameDragLayoutObject {
        object,
        document: document.clone(),
    }))
}

/// `To<LayoutImage>(element.GetLayoutObject())->CachedImage()`
/// (drag_controller.cc CanDragImage, layout_image.h): the image resource of
/// the element's LayoutImage, read on the frame Document's resources.
pub fn CachedImage(
    layout: LayoutOutput<'_>,
    document: &Rc<DomEventTargets>,
    element: &EventTargetRef,
) -> Option<Rc<DOMImageResourceContent>> {
    let object = layout.MouseCoordinateLayout(interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(element)?)?;
    let resource = object.DragResourceImageFacts()?.resource_id?;
    document.ReadDocument(|d| d.ImageResourceContentById(resource))
}

/// `node->GetLayoutObject()->AbsoluteBoundingBoxRectIncludingDescendants()`
/// (drag_controller.cc PopulateDragDataTransfer, the DHTML drag image
/// offset), in the frame's absolute coordinates.
pub fn AbsoluteBoundingBoxIncludingDescendants(
    layout: LayoutOutput<'_>,
    document: &Rc<DomEventTargets>,
    node: &EventTargetRef,
) -> Option<gfx::Rect> {
    let object = layout.MouseCoordinateLayout(interaction_event_dispatch::core::dom::events::node_event_targets::HostTargetId(node)?)?;
    Some(layout.AbsoluteBoundingBoxIncludingDescendants(&object))
}
