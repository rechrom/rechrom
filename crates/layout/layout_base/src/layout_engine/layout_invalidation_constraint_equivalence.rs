//! Image catalog equivalence the `ImagesChanged` door uses to choose between
//! LayoutImage::ImageChanged's layout and paint-only invalidation.
//!
//! Image geometry comparisons are invalidation decisions and keep an
//! out-of-line package sampling frame.

#![allow(non_snake_case)]

fn SameImageGeometry(
    a: &crate::internal::layout_input::PaintImage,
    b: &crate::internal::layout_input::PaintImage,
) -> bool {
    a.id == b.id
        && a.paint_image_id == b.paint_image_id
        && a.width == b.width
        && a.height == b.height
        && a.resolution_scale == b.resolution_scale
        && a.orientation == b.orientation
        && a.document_container_key == b.document_container_key
}

pub(super) fn SameImageCatalogGeometry(
    a: &[crate::internal::layout_input::PaintImage],
    b: &[crate::internal::layout_input::PaintImage],
) -> bool {
    a.len() == b.len()
        && a.iter().all(|left| {
            b.iter()
                .find(|right| right.id == left.id)
                .is_some_and(|right| SameImageGeometry(left, right))
        })
}

pub(super) fn SameShapeImageCatalog(
    a: &[crate::internal::layout_input::PaintImage],
    b: &[crate::internal::layout_input::PaintImage],
) -> bool {
    a.len() == b.len()
        && a.iter().all(|left| {
            b.iter()
                .find(|right| right.id == left.id)
                .is_some_and(|right| right.revision == left.revision)
        })
}
