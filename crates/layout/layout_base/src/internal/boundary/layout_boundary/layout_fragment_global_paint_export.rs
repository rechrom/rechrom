//! Document-global paint facts read live from the resident source tree.
//!
//! Canvas background selection (ViewPainter / BackgroundTransfersToView),
//! the document background painted on paginated pages and their
//! LayoutView-global positioning facts are read at paint time through a
//! fragment's LayoutObject View(), as Chromium's painters read the LayoutView
//! and document element. Nothing here is published into per-fragment slots.

#![allow(non_snake_case)]

use super::*;
use crate::fragment_tree::CanvasBackgroundPaintView;

/// Document::body() for the canvas background: the first child of the
/// document element with the body role (document.cc FirstBodyElement), read
/// from the retained node metadata rather than a document-order object list.
fn BodyLayoutObject(root_object: &LayoutObject) -> *const LayoutObject {
    if root_object.IsBody() {
        return root_object;
    }
    let Some(node) = root_object.GetNode() else {
        return std::ptr::null();
    };
    if !node.IsContainerNode() {
        return std::ptr::null();
    }
    let mut child = node.firstChild();
    while let Some(current) = child {
        // Document::body() (document.cc FirstBodyElement).
        if current.IsDocumentBody() {
            return crate::internal::layout_object::LayoutObjectFromNode(current);
        }
        child = current.nextSibling();
    }
    std::ptr::null()
}

/// The selected element's own background facts, borrowed from its resident
/// paint slot. The style is the selected fragment's live ComputedStyle
/// (the element's StyleRef(), which ViewPainter reads,
/// view_painter.cc:76-262); borders, padding and size come from the
/// resident fragment.
fn SelectedFragmentBackground<'a>(
    cursor: crate::layout_engine::PaintFragmentCursor<'a>,
    live_size: bool,
) -> CanvasBackgroundPaintView<'a> {
    let data = cursor.PaintData();
    // LayoutBox::StitchedSize() of the resident box. The slot's stored
    // `size` is fixture-only (production never writes it). Rechrom's root
    // fragment is the LayoutView, whose live size is the viewport rather
    // than the document element's box, so the painted root geometry is
    // replaced by LayoutView::DocumentElementBorderBoxSize in
    // RootFragmentBackground. LayoutView invalidation (`live_size`) compares
    // the resident box size.
    let size = data.ViewStitchedDecoration().map_or_else(
        || if live_size { data.ViewSize() } else { data.size },
        |decoration| decoration.size,
    );
    let border = data.Borders();
    let padding = data.Padding();
    CanvasBackgroundPaintView {
        style: cursor.Style(),
        effective_zoom: data.paint.effective_zoom,
        document_element_node_id: 0,
        // LayoutBox::PreviousSize() and the saved previous content box and
        // scrollable overflow (box_paint_invalidator.cc ComputeViewBackground-
        // Invalidation reads them from the root box).
        previous_document_element_geometry: data.paint.PreviousBoxGeometry(),
        document_element_paint_offset: Offset::default(),
        document_element_size: size,
        document_element_border: border,
        document_element_padding: padding,
        document_element_content_box: FragmentPaintRect {
            offset: Offset {
                x: border.left + padding.left,
                y: border.top + padding.top,
            },
            size: data.ViewContentSize(),
        },
        document_element_scrollable_overflow: data.paint.scrollable_overflow,
        document_element_has_transform: false,
        background_fill_layer_count: data.paint.background_fill_layer_count,
        background_any_local_attachment_image: data.paint.background_any_local_attachment_image,
        background_any_layer_uses_content_box: data.paint.background_any_layer_uses_content_box,
    }
}

/// The first resident fragment of `object` that carries a paint source,
/// through LayoutBox's retained fragment list or InlineCursor (no walk).
fn SourceFragment<'a>(
    output: crate::layout_engine::PaintFragmentCursor<'a>,
    object: &'a LayoutObject,
) -> Option<crate::layout_engine::PaintFragmentCursor<'a>> {
    let id = InputId(object);
    if id != 0 && output.ViewNodeId() == id && output.paint.HasSource() {
        return Some(output);
    }
    output
        .ForLayoutObject(object)
        .filter(|cursor| cursor.paint.HasSource())
}

/// `GetDocument().documentElement()->GetLayoutObject()` reached from the
/// LayoutView, as ViewPainter::PaintBoxDecorationBackground and
/// PaintRootElementGroup read it (view_painter.cc:76-262, 264-449). The
/// document element's box is the LayoutView's child (Document::
/// AttachLayoutTree), or a top-layer child of it when it is fullscreen.
pub(crate) fn DocumentElementObject(view: &LayoutObject) -> Option<&LayoutObject> {
    let view = unsafe { DynamicTo::<LayoutView>(view as *const LayoutObject).as_ref() }?;
    unsafe { view.DocumentElementBox().as_ref() }
}

/// The document element's own background facts, from its own box (a child
/// of the LayoutView): the root element's border box is the canvas
/// background positioning area (view_painter.cc PaintRootElementGroup;
/// background_image_geometry.cc uses the root box's PhysicalBorderBoxRect).
fn RootFragmentBackground<'a>(
    view: &'a LayoutObject,
    output: crate::layout_engine::PaintFragmentCursor<'a>,
) -> Option<CanvasBackgroundPaintView<'a>> {
    let root_object = DocumentElementObject(view)?;
    let cursor = SourceFragment(output, root_object)?;
    // The root box's live border-box size (LayoutBox::StitchedSize).
    Some(SelectedFragmentBackground(cursor, true))
}

/// The element whose background the canvas paints: the body when it
/// propagates per LayoutBoxModelObject::BackgroundTransfersToView
/// (core/layout/layout_box_model_object.cc:1123-1151), else the root.
fn CanvasBackgroundSource(root_object: &LayoutObject) -> &LayoutObject {
    let body = unsafe { BodyLayoutObject(root_object).as_ref() };
    let body_transfers = body.is_some_and(|body| {
        let model = DynamicTo::<LayoutBoxModelObject>(body as *const LayoutObject);
        !model.is_null() && unsafe { &*model }.BackgroundTransfersToViewDefault()
    });
    match body {
        Some(body) if body_transfers => body,
        _ => root_object,
    }
}

fn RootElementPaintOffset(root_object: &LayoutObject) -> Offset {
    let root_box = DynamicTo::<LayoutBox>(root_object as *const LayoutObject);
    if root_box.is_null() {
        return Offset::default();
    }
    let offset = unsafe { &*root_box }.FirstFragment().PaintOffset();
    Offset {
        x: Number(offset.left),
        y: Number(offset.top),
    }
}

/// Source: ViewPainter::PaintBoxDecorationBackground and
/// PaintRootElementGroup (core/paint/view_painter.cc:76-262, 264-449) paint
/// the root element's background, or the body's when it propagates per
/// LayoutBoxModelObject::BackgroundTransfersToView
/// (core/layout/layout_box_model_object.cc:1123-1151), positioned by the
/// document element's border box. `output` is the LayoutView root fragment.
/// The result is returned even when transparent, for LayoutView background
/// invalidation; CanvasBackgroundForRoot applies the painting admission.
pub(crate) fn ViewBackgroundForRoot<'a>(
    view: &'a LayoutObject,
    output: crate::layout_engine::PaintFragmentCursor<'a>,
) -> Option<CanvasBackgroundPaintView<'a>> {
    if !view.ShouldApplyRootBackgroundBehaviorForLayout() {
        return None;
    }
    let root_object = DocumentElementObject(view)?;
    let root_geometry = RootFragmentBackground(view, output)?;
    let source = CanvasBackgroundSource(root_object);
    let mut canvas = SelectedFragmentBackground(SourceFragment(output, source)?, false);
    canvas.document_element_node_id = InputId(root_object);
    canvas.document_element_size = root_geometry.document_element_size;
    // RootBox::FirstFragment().PaintOffset(), in LayoutView contents space.
    canvas.document_element_paint_offset = RootElementPaintOffset(root_object);
    canvas.document_element_border = root_geometry.document_element_border;
    canvas.document_element_padding = root_geometry.document_element_padding;
    canvas.previous_document_element_geometry = root_geometry.previous_document_element_geometry;
    canvas.document_element_content_box = root_geometry.document_element_content_box;
    canvas.document_element_scrollable_overflow =
        root_geometry.document_element_scrollable_overflow;
    canvas.document_element_has_transform = root_object.HasTransform();
    Some(canvas)
}

/// The root geometry ViewBackgroundForRoot records (document element size,
/// borders, padding, content box, scrollable overflow, previous geometry and
/// transform), without the canvas background source selection. Its style
/// and background-layer facts are the document element's own, not the
/// selected source's; LayoutView invalidation reads those from
/// ViewBackgroundForRoot only when this geometry changed.
pub(crate) fn ViewBackgroundRootGeometryForRoot<'a>(
    view: &'a LayoutObject,
    output: crate::layout_engine::PaintFragmentCursor<'a>,
) -> Option<CanvasBackgroundPaintView<'a>> {
    if !view.ShouldApplyRootBackgroundBehaviorForLayout() {
        return None;
    }
    let root_object = DocumentElementObject(view)?;
    let mut root = RootFragmentBackground(view, output)?;
    root.document_element_node_id = InputId(root_object);
    root.document_element_paint_offset = RootElementPaintOffset(root_object);
    root.document_element_has_transform = root_object.HasTransform();
    Some(root)
}

/// ViewBackgroundForRoot when it paints anything: a transparent canvas
/// background without images records no canvas drawing.
pub(crate) fn CanvasBackgroundForRoot<'a>(
    root_object: &'a LayoutObject,
    output: crate::layout_engine::PaintFragmentCursor<'a>,
) -> Option<CanvasBackgroundPaintView<'a>> {
    // ViewPainter reads the propagated background straight from the
    // selected element's ComputedStyle (view_painter.cc:76-262). Decide the
    // painting admission from that live style first, so a transparent canvas
    // (the common case) does not assemble the root/body background view.
    if !root_object.ShouldApplyRootBackgroundBehaviorForLayout() {
        return None;
    }
    // `root_object` is the LayoutView; the selection starts at the document
    // element's own box.
    let Some(document_element) = DocumentElementObject(root_object) else {
        return None;
    };
    let style = CanvasBackgroundSource(document_element).StyleRef();
    if !(layout_style_paint::style_paint_values::StyleColor(style, style.BackgroundColor())
        .alpha
        > 0.0
        || style.HasBackgroundImage())
    {
        return None;
    }
    // The selected fragment's Style() is that same StyleRef(), so the
    // admission above is the view's.
    ViewBackgroundForRoot(root_object, output)
}

/// The document element's own background facts for an arbitrary fragment of
/// the result, reached through its LayoutObject's View(): LayoutView::StyleRef()
/// as a kPageBorderBox paints it (BoxFragmentPainter, document canvas on each
/// page). `output` is any cursor of the same result.
pub(crate) fn DocumentElementBackgroundForObject<'a>(
    object: &'a LayoutObject,
    output: crate::layout_engine::PaintFragmentCursor<'a>,
) -> Option<CanvasBackgroundPaintView<'a>> {
    let view = unsafe { (object.View() as *const LayoutObject).as_ref() }?;
    RootFragmentBackground(view, output)
}

/// LayoutView-global BoxBackgroundPaintContext facts of a paginated document
/// background (view_painter.cc:397-402): the document element's positioning
/// size and borders/padding, its first fragment's paint offset, and whether
/// it has a background fixed to the viewport. Read live from the LayoutView
/// of `object` and its resident root fragment; the page-local link and page
/// area offsets are read by ResidentBoxGeometry from the page fragment.
pub(crate) fn PageBackgroundViewFacts(
    object: &LayoutObject,
) -> Option<(crate::fragment_tree::PageBackgroundPaintData, Offset)> {
    let view = unsafe { (object.View() as *const LayoutObject).as_ref() }?;
    // The document element's own box (view_painter.cc:397-402 reads the
    // root element's box geometry), a child of the LayoutView.
    let root_object = DocumentElementObject(view)?;
    let root_box = unsafe { DynamicTo::<LayoutBox>(root_object as *const LayoutObject).as_ref() }?;
    if root_box.PhysicalFragmentCount() == 0 {
        return None;
    }
    let fragment = unsafe { &*root_box.GetPhysicalFragment(0) };
    // The root slot's stitched decoration size, else its border-box size.
    let positioning_size = ExportStitchedDecorationData(fragment).map_or_else(
        || {
            let size = fragment.Size();
            Size {
                width: size.width.ToDouble(),
                height: size.height.ToDouble(),
            }
        },
        |decoration| decoration.size,
    );
    let border = fragment.Borders();
    let padding = fragment.Padding();
    Some((
        crate::fragment_tree::PageBackgroundPaintData {
            positioning_size,
            positioning_area_offset: Offset::default(),
            border: Edges {
                top: border.top.ToDouble(),
                right: border.right.ToDouble(),
                bottom: border.bottom.ToDouble(),
                left: border.left.ToDouble(),
            },
            padding: Edges {
                top: padding.top.ToDouble(),
                right: padding.right.ToDouble(),
                bottom: padding.bottom.ToDouble(),
                left: padding.left.ToDouble(),
            },
            // The LayoutView carries the propagated root background
            // (StyleResolver::PropagateStyleToViewport), so its fixed
            // attachment flag is the canvas background's.
            has_background_fixed_to_viewport: view.IsBackgroundAttachmentFixedObject(),
        },
        RootElementPaintOffset(root_object),
    ))
}
