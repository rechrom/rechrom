//! Common Blink types used to construct the four property trees.
pub(crate) use memory_allocator::MemoryAllocator;
pub(crate) use std::cell::Cell;
pub(crate) use std::collections::BTreeMap;
pub(crate) use std::sync::Arc;

pub(crate) use layout::object::LayoutObject;
pub(crate) use layout::result::FragmentKind;
pub(crate) use layout::result::PaintFragmentCursor;
pub(crate) use layout::result::{FragmentPaintData, TextCombinePaintData};
pub(crate) use layout::values::NodeKind;
pub(crate) use layout_style::style::computed_style::ComputedStyle;
pub(crate) use paint_input_types::layout_input::{
    Edges, Offset, PaintClipPathChild, PaintImage, PaintPathCommand, PaintPathVerb, Size,
    TransformMatrix,
};
pub(crate) use paint_input_types::paint_input::{
    BackgroundBox, ClipPathLength, ClipPathPaint, ClipPathRadiusKind, ClipPathReferenceBox,
    ClipPathShapeRadius, PaintBlendMode, PaintCornerRadii, PaintCornerRadius, PaintFilterOperation,
    PaintFilterType, PaintMaskImageState, PaintMaskLayer, PaintReflectionDirection, PaintTransform,
    PaintTransformOrigin, PaintTransformReferenceBox, SvgFilterPrimitiveKind,
};
pub(crate) use paint_input_types::PaintResources;
pub(crate) use style_values::EPosition;

pub(crate) use crate::background::{ResolveBackgroundTile, ResolveBackgroundTileSize};
pub(crate) use crate::border::{
    ConicRoundedRectPath, ExpandCornerRadiiEdges, IncludedBorderEdges,
    OutsetCornerRadiiWithCorrection, ResolveCornerRadiiForStyle,
};
pub(crate) use crate::nine_piece::NinePieceImageGeometry;
pub(crate) use crate::reasons::CompositingReasonFinder;
pub(crate) use paint_artifact::geometry_mapper::{
    MultiplyTransforms, ResolveLocalTransformAroundReferenceBox, ResolvePaintTransform,
    ResolveTransformReferenceRect, TranslationTransform,
};
pub(crate) use paint_artifact::paint_property_tree::{
    ClipPaintPropertyNode, EffectPaintPropertyNode, PaintBackfaceVisibility,
    PaintCompositorStickyConstraint, PaintPropertyChangeType, PaintPropertyKey,
    PaintPropertyNodeStore, PaintPropertyOwner, PaintPropertyRole, ScrollPaintPropertyNode,
    TransformPaintPropertyNode,
};
pub(crate) use paint_artifact::{DisplayMaskLayer, ResolveDocumentImageContainerKey};
pub(crate) use prepaint_data::fragment::PrePaintFragmentData;
pub(crate) use prepaint_data::slots::ObjectPaintPropertySlot;

pub(crate) use crate::shader::ResolvePaintShader;
pub(crate) use paint_artifact::PaintRect;
