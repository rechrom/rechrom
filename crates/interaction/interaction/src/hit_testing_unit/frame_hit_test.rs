//! LayoutView::HitTest's prepared resident query built from one borrowed
//! [`FrameView`]: the generalisation of the embedder's former per-frame
//! `QueryFrame` assembly. The view lends the Document, the LayoutView's
//! resident output and fragments, the Page's PaintLayers, the platform path
//! services and the frame tree (for LayoutEmbeddedContent's child frames);
//! the query lives only inside the caller's closure.
use super::pointer_hit_test::{
    InteractionTextSettings, PointerGeometryError, PreparedPointerHitTest,
};
use interaction_hit_testing::frame::{FrameTreeChildFrames, FrameView};
use layout::result::PaintFragmentCursor;

/// LayoutView::HitTest over `view`'s resident owners (the caller ran the
/// `LifecycleTarget::PrePaintClean` barrier first, outside the view).
/// `text_settings` are the Page's Settings::GetEditingBehaviorType and UI
/// locale (touch adjustment's context-menu candidates read them).
pub fn WithPreparedHitTest<T>(
    view: &FrameView<'_>,
    text_settings: Option<&InteractionTextSettings>,
    read: impl FnOnce(&PreparedPointerHitTest<'_>) -> T,
) -> Result<T, PointerGeometryError> {
    let output = view.LayoutOutput().ok_or(PointerGeometryError::NoLayout)?;
    let retained = view.LayoutResult().ok_or(PointerGeometryError::NoLayout)?;
    let fragments = PaintFragmentCursor::TryFromHandle(retained.Handle())
        .ok_or(PointerGeometryError::NoLayout)?;
    let child_frames = FrameTreeChildFrames { tree: view.tree };
    let query = PreparedPointerHitTest {
        document: view.document,
        layout: output,
        fragments,
        paint: view.paint,
        paths: view.paths,
        child_frames: &child_frames,
        viewport: view,
        text_settings,
        native_paths: view.native_paths.clone(),
        editing_positions: view.editing_positions.clone(),
    };
    Ok(read(&query))
}
