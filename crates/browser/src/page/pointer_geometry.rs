//! Owner resolution and the lifecycle barrier for the frame client's
//! remaining hit-test callers. The hit-test computations (LayoutView::HitTest,
//! touch adjustment, touch action, coordinate conversion) run in Interaction
//! over the frame's borrowed `FrameView` (`FramePointerGeometry`,
//! `WithPreparedHitTest`); this file only resolves the frame's owners and
//! lends its view.
use super::local_frame::{FrameTree, LocalFrame};
use super::*;
use interaction::embedder::frame::{FrameViewError, WithPreparedHitTest};
use interaction::embedder::hit_test::{
    FramePointerGeometry, HitTestLocation, PointerGeometryError, PointerHit,
    PreparedPointerHitTest,
};

/// The Document `client` was bound to, current or not.
pub(super) fn ClientDocument(client: &FrameClient) -> Option<Rc<FrameDocument>> {
    client.document.upgrade()
}

/// LocalFrameView's owners: the frame and the Document `client` serves while
/// that Document is still the frame's current, attached one and the frame
/// has a Page (LocalFrame::GetPage).
pub(super) fn ClientOwners(
    client: &FrameClient,
) -> Result<(Rc<LocalFrame>, Rc<FrameDocument>), PointerGeometryError> {
    let frame = client.Frame().ok_or(PointerGeometryError::Detached)?;
    let doc = ClientDocument(client).ok_or(PointerGeometryError::Detached)?;
    if !frame.IsCurrentRuntime(&doc) {
        return Err(PointerGeometryError::Detached);
    }
    frame.Page().ok_or(PointerGeometryError::Detached)?;
    Ok((frame, doc))
}

/// A shared handle on the same frame client, for the services a query hands
/// on as `Rc<dyn …>` (the hit node's editing positions, selection views).
pub(super) fn SharedClient(client: &FrameClient) -> Rc<FrameClient> {
    Rc::new(FrameClient {
        frame: client.frame.clone(),
        document: client.document.clone(),
    })
}

/// A FrameHost failure as the pointer geometry reports it.
fn GeometryError(error: FrameViewError) -> PointerGeometryError {
    match error {
        FrameViewError::Detached => PointerGeometryError::Detached,
        _ => PointerGeometryError::NoLayout,
    }
}

/// LayoutView::HitTest updates the local root's LocalFrameView lifecycle to
/// PrePaintClean before its resident layer query; a child frame's query
/// prepares the same local-root lifecycle.
pub(super) fn PreparePointerLifecycle(client: &FrameClient) -> Result<(), PointerGeometryError> {
    // The FrameHost's PrePaintClean lifecycle door.
    let frame = client.Frame().ok_or(PointerGeometryError::Detached)?;
    super::frame_view_host::PreparePrePaintClean(&frame).map_err(GeometryError)
}

/// LayoutView::HitTest over the client's frame after the lifecycle barrier.
pub(super) fn PointerQuery<T>(
    client: &FrameClient,
    read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
) -> Result<T, PointerGeometryError> {
    ClientOwners(client)?;
    // Prepare the original local-root/child PrePaint owners as one lifecycle
    // barrier, then release all loans before a listener can run.
    PreparePointerLifecycle(client)?;
    PointerQueryNoLifecycleUpdate(client, read)
}

/// LayoutView::HitTestNoLifecycleUpdate over the client's frame: the
/// frame's `FrameView` with the Page's text settings.
pub(super) fn PointerQueryNoLifecycleUpdate<T>(
    client: &FrameClient,
    read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
) -> Result<T, PointerGeometryError> {
    let (frame, _) = ClientOwners(client)?;
    let page = frame.Page().ok_or(PointerGeometryError::Detached)?;
    let text_settings = page.interaction_text_settings.borrow().clone();
    let binding = super::frame_view_host::FrameViewHost::Binding(&frame)
        .ok_or(PointerGeometryError::Detached)?;
    binding
        .ReadView(|view| WithPreparedHitTest(view, text_settings.as_ref(), read))
        .map_err(GeometryError)?
}

/// The local root's EventHandler hit test into child frame content
/// (event_handler.cc HitTestResultAtLocation), lifecycle barrier included.
pub(super) fn MainFrameHitTest(
    tree: &FrameTree,
    location: HitTestLocation,
    request_bits: u32,
) -> Result<PointerHit, PointerGeometryError> {
    let binding = super::frame_view_host::FrameViewHost::Binding(&tree.main_frame)
        .ok_or(PointerGeometryError::Detached)?;
    FramePointerGeometry::new(binding, None).HitTest(location, request_bits)
}
