use crate::*;

/// A table's grid rect relative to its fragment: TablePainter paints the
/// table's background and mask on `WritingModeConverter(fragment_.Style()
/// .GetWritingDirection(), fragment_.Size()).ToPhysical(fragment_
/// .TableGridRect())` (core/paint/table_painters.cc:421-429), read from the
/// resident table fragment. None for anything but a table.
pub(crate) fn TableGridPhysicalRect(fragment: &FragmentPaintData) -> Option<PaintRect> {
    let table = fragment.ResidentBoxFragment().filter(|table| table.IsTable())?;
    let grid = layout_geometry::geometry::writing_mode_converter::WritingModeConverter::new(
        table.Style().GetWritingDirection(),
        table.Size(),
    )
    .ToPhysicalRect(table.TableGridRect());
    Some(PaintRect {
        x: grid.offset.left.ToDouble(),
        y: grid.offset.top.ToDouble(),
        width: grid.size.width.ToDouble(),
        height: grid.size.height.ToDouble(),
    })
}

pub(crate) fn MaskBox(
    fragment: &FragmentPaintData,
    absolute_offset: Offset,
    box_type: BackgroundBox,
) -> PaintRect {
    let box_type = UsedMaskGeometryBox(box_type);
    let mut rect = PaintRect {
        x: absolute_offset.x,
        y: absolute_offset.y,
        width: fragment.ViewSize().width,
        height: fragment.ViewSize().height,
    };
    if let Some(grid) = TableGridPhysicalRect(fragment) {
        rect = PaintRect {
            x: absolute_offset.x + grid.x,
            y: absolute_offset.y + grid.y,
            width: grid.width,
            height: grid.height,
        };
    } else if let Some(fieldset) = fragment.ViewFieldset() {
        // FieldsetPainter::PaintMask contracts the paint rect by the same
        // legend-derived outsets used for its decoration background. Resolve
        // CSS mask-origin/mask-clip against that contracted border box while
        // the immutable fragment geometry is still available.
        rect.x += fieldset.border_outsets.left;
        rect.y += fieldset.border_outsets.top;
        rect.width =
            (rect.width - fieldset.border_outsets.left - fieldset.border_outsets.right).max(0.0);
        rect.height =
            (rect.height - fieldset.border_outsets.top - fieldset.border_outsets.bottom).max(0.0);
    }
    if box_type == BackgroundBox::kBorderBox {
        return rect;
    }
    let border = IncludedBorderEdges(fragment);
    rect = PaintRect {
        x: rect.x + border.left,
        y: rect.y + border.top,
        width: (rect.width - border.left - border.right).max(0.0),
        height: (rect.height - border.top - border.bottom).max(0.0),
    };
    if box_type == BackgroundBox::kPaddingBox {
        return rect;
    }
    PaintRect {
        x: rect.x + fragment.Padding().left,
        y: rect.y + fragment.Padding().top,
        width: fragment.ViewContentSize().width,
        height: fragment.ViewContentSize().height,
    }
}

pub(crate) fn MaskPositioningBox(
    fragment: &FragmentPaintData,
    absolute_offset: Offset,
    box_type: BackgroundBox,
) -> PaintRect {
    let box_type = UsedMaskGeometryBox(box_type);
    let Some(stitched) = fragment.ViewStitchedDecoration() else {
        return MaskBox(fragment, absolute_offset, box_type);
    };
    let mut rect = PaintRect {
        x: absolute_offset.x + stitched.fragment_origin.x - stitched.fragment_offset.x,
        y: absolute_offset.y + stitched.fragment_origin.y - stitched.fragment_offset.y,
        width: stitched.size.width,
        height: stitched.size.height,
    };
    if box_type == BackgroundBox::kBorderBox {
        return rect;
    }
    rect = PaintRect {
        x: rect.x + fragment.Borders().left,
        y: rect.y + fragment.Borders().top,
        width: (rect.width - fragment.Borders().left - fragment.Borders().right).max(0.0),
        height: (rect.height - fragment.Borders().top - fragment.Borders().bottom).max(0.0),
    };
    if box_type == BackgroundBox::kPaddingBox {
        return rect;
    }
    PaintRect {
        x: rect.x + fragment.Padding().left,
        y: rect.y + fragment.Padding().top,
        width: (rect.width - fragment.Padding().left - fragment.Padding().right).max(0.0),
        height: (rect.height - fragment.Padding().top - fragment.Padding().bottom).max(0.0),
    }
}

pub(crate) fn SvgMaskReferenceBox(
    fragment: &FragmentPaintData,
    absolute_offset: Offset,
    box_type: BackgroundBox,
) -> Result<PaintRect, &'static str> {
    let reference_box = match box_type {
        BackgroundBox::kBorderBox
        | BackgroundBox::kPaddingBox
        | BackgroundBox::kContentBox
        | BackgroundBox::kFillBox => ClipPathReferenceBox::kFillBox,
        BackgroundBox::kStrokeBox => ClipPathReferenceBox::kStrokeBox,
        BackgroundBox::kViewBox => ClipPathReferenceBox::kViewBox,
        BackgroundBox::kText
        | BackgroundBox::kNoClip
        | BackgroundBox::kBorderArea
        | BackgroundBox::kBorderAreaText => return Err("mask-origin geometry is invalid for SVG"),
    };
    if matches!(
        reference_box,
        ClipPathReferenceBox::kFillBox | ClipPathReferenceBox::kStrokeBox
    ) && fragment.GetLayoutObject().is_none_or(|object| {
        object.PaintSvgShape().is_none() && object.PaintSvgObjectBoundingBox().is_none()
    }) {
        return Err("SVG container mask reference-box geometry");
    }
    // SVGResources::ReferenceBoxForEffects(kStrokeBox) reads the Layout
    // owner's StrokeBoundingBox, which ClipPathReferenceRect borrows.
    if reference_box == ClipPathReferenceBox::kStrokeBox
        && fragment
            .GetLayoutObject()
            .and_then(LayoutObject::PaintSvgStrokeBoundingBox)
            .is_none()
    {
        return Err("exact SVG stroke-box geometry");
    }
    Ok(ClipPathReferenceRect(
        fragment,
        absolute_offset,
        reference_box,
    ))
}

pub(crate) fn SvgMaskPaintingArea(
    fragment: &FragmentPaintData,
    absolute_offset: Offset,
    clip: BackgroundBox,
    positioning: PaintRect,
) -> Result<(PaintRect, bool), &'static str> {
    match clip {
        BackgroundBox::kText | BackgroundBox::kNoClip => {
            let visual = fragment
                .ViewInkOverflow()
                .or(fragment.ViewContentsInkOverflow())
                .or(fragment.ViewSelfInkOverflow())
                .ok_or("source SVG visual-overflow geometry")?;
            Ok((
                PaintRect {
                    x: absolute_offset.x + visual.offset.x,
                    y: absolute_offset.y + visual.offset.y,
                    width: visual.size.width,
                    height: visual.size.height,
                },
                false,
            ))
        }
        BackgroundBox::kContentBox | BackgroundBox::kFillBox | BackgroundBox::kPaddingBox => {
            Ok((positioning, true))
        }
        BackgroundBox::kBorderBox
        | BackgroundBox::kStrokeBox
        | BackgroundBox::kBorderArea
        | BackgroundBox::kBorderAreaText => Ok((
            SvgMaskReferenceBox(fragment, absolute_offset, BackgroundBox::kStrokeBox)?,
            true,
        )),
        BackgroundBox::kViewBox => Ok((
            SvgMaskReferenceBox(fragment, absolute_offset, BackgroundBox::kViewBox)?,
            true,
        )),
    }
}

pub(crate) fn MaskClipRadii(fragment: &FragmentPaintData, box_type: BackgroundBox) -> PaintCornerRadii {
    let box_type = UsedMaskGeometryBox(box_type);
    let mut inset = Edges::default();
    if box_type != BackgroundBox::kBorderBox {
        inset = IncludedBorderEdges(fragment);
    }
    if box_type == BackgroundBox::kContentBox {
        inset.top += fragment.Padding().top;
        inset.right += fragment.Padding().right;
        inset.bottom += fragment.Padding().bottom;
        inset.left += fragment.Padding().left;
    }
    let outer_size = TableGridPhysicalRect(fragment).map(|grid| Size {
        width: grid.width,
        height: grid.height,
    });
    let outer_size = outer_size.map_or_else(
        || {
            fragment
                .ViewFieldset()
                .map_or(fragment.ViewSize(), |fieldset| Size {
                    width: (fragment.ViewSize().width
                        - fieldset.border_outsets.left
                        - fieldset.border_outsets.right)
                        .max(0.0),
                    height: (fragment.ViewSize().height
                        - fieldset.border_outsets.top
                        - fieldset.border_outsets.bottom)
                        .max(0.0),
                })
        },
        |grid_size| grid_size,
    );
    match fragment.Style() {
        Some(style) => {
            ResolveCornerRadiiForStyle(style, &fragment.BorderSides(), outer_size, inset)
        }
        None => PaintCornerRadii::default(),
    }
}

pub(crate) fn UsedMaskGeometryBox(box_type: BackgroundBox) -> BackgroundBox {
    match box_type {
        BackgroundBox::kPaddingBox => BackgroundBox::kPaddingBox,
        BackgroundBox::kContentBox => BackgroundBox::kContentBox,
        BackgroundBox::kBorderBox
        | BackgroundBox::kFillBox
        | BackgroundBox::kStrokeBox
        | BackgroundBox::kViewBox
        | BackgroundBox::kNoClip
        | BackgroundBox::kText
        | BackgroundBox::kBorderArea
        | BackgroundBox::kBorderAreaText => BackgroundBox::kBorderBox,
    }
}

pub(crate) fn FindMaskImage(resources: Option<&PaintResources>, id: u64) -> &PaintImage {
    let Some(resources) = resources else {
        panic!("mask paint has no PaintResources");
    };
    let images = &resources.images;
    let Some(found) = images.iter().find(|image| image.id == id) else {
        panic!("mask image resource id is missing");
    };
    if found.width == 0
        || found.height == 0
        || !found.resolution_scale.is_finite()
        || found.resolution_scale <= 0.0
        || found
            .BitmapPixels()
            .is_some_and(|pixels| pixels.len() != found.width as usize * found.height as usize * 4)
    {
        panic!("mask image resource is invalid");
    }
    found
}

pub fn ResolveMaskLayers(
    fragment: &FragmentPaintData,
    resources: Option<&PaintResources>,
    absolute_offset: Offset,
    pixel_snap_scale: f64,
    layers: &[PaintMaskLayer],
) -> Vec<DisplayMaskLayer> {
    let mut output = Vec::with_capacity(layers.len());
    // CSSMaskPainter / BoxPainterBase read these from the masked object's
    // `StyleRef()` (image-orientation, image-rendering, color-scheme).
    let style = fragment.Style();
    let respect_image_orientation = style.is_some_and(|style| {
        style.ImageOrientation()
            == foundation::RespectImageOrientationEnum::kRespectImageOrientation
    });
    let image_interpolation_quality = style.map_or(
        foundation::InterpolationQuality::kInterpolationMedium,
        ComputedStyle::GetInterpolationQuality,
    );
    let dark_color_scheme = style.filter(|style| !style.ColorSchemeFlagsIsNormal()).map(|style| {
        u8::from(matches!(
            style.UsedColorScheme(),
            layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
        ))
    });
    for layer in layers {
        if let Some(reason) = layer.source_error.as_ref() {
            std::panic::panic_any(foundation::UnsupportedLayout::new(format!(
                "unsupported SVG mask resource: {reason}"
            )));
        }
        if let Some(reference) = layer.svg_reference.as_ref().filter(|_| foundation::WEB_MODULES.svg.is_some()) {
            let object = ClipPathReferenceRect(
                fragment,
                absolute_offset,
                if IsSvgEffectChild(fragment.paint.SourceKind()) {
                    ClipPathReferenceBox::kFillBox
                } else {
                    ClipPathReferenceBox::kBorderBox
                },
            );
            let mut resolved = DisplayMaskLayer {
                clip_rect: object,
                tile_rect: object,
                mode: layer.mode,
                composite: layer.composite,
                source_error: layer.source_error.clone(),
                ..Default::default()
            };
            if let Some(graph) = reference.graph.as_deref() {
                // Source: core/paint/svg_mask_painter.cc (SVGMaskPainter::
                // Paint) and core/layout/svg/svg_resources.cc
                // (SVGResources::ReferenceBoxForEffects): the reference box
                // of a masked SVG child is its ObjectBoundingBox, for a
                // container LayoutSVGContainer::ObjectBoundingBox (the union
                // of its children). `object` above is that box
                // (ClipPathReferenceRect kFillBox reads
                // LayoutObject::PaintSvgObjectBoundingBox), so
                // objectBoundingBox maskUnits / maskContentUnits resolve
                // against it for groups as for shapes
                // (LayoutSVGResourceMasker::ResourceBoundingBox; an empty
                // box yields an empty mask region, as in Chromium).
                if resolved.source_error.is_none() {
                    if let Some(viewport) = reference.viewport {
                        let zoom = if IsSvgEffectChild(fragment.paint.SourceKind()) {
                            1.0
                        } else {
                            f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom()))
                        };
                        let (region, shader) = crate::shader::ResolveLocalSvgMask(
                            graph,
                            object,
                            absolute_offset,
                            zoom,
                            viewport,
                            resources,
                        );
                        resolved.clip_rect = region;
                        resolved.tile_rect = region;
                        resolved.paint_shader = shader;
                    } else {
                        resolved.source_error = Some("missing SVG mask resource viewport".into());
                    }
                }
            }
            if let Some(reason) = resolved.source_error.as_ref() {
                // Validate before culling: a zero-sized SVG group must not turn
                // unsupported resource content into a successful empty mask.
                std::panic::panic_any(foundation::UnsupportedLayout::new(format!(
                    "unsupported SVG mask resource: {reason}"
                )));
            }
            output.push(resolved);
            continue;
        }
        if !layer.image.position.x.is_finite() || !layer.image.position.y.is_finite() {
            panic!("mask position must be finite");
        }
        let svg_effect_child = IsSvgEffectChild(fragment.paint.SourceKind());
        let (positioning, clip, has_clip) = if svg_effect_child {
            let positioning = SvgMaskReferenceBox(fragment, absolute_offset, layer.image.origin)
                .unwrap_or_else(|reason| {
                    std::panic::panic_any(foundation::UnsupportedLayout::new(format!(
                        "unsupported SVG mask image geometry: {reason}"
                    )))
                });
            let (clip, has_clip) =
                SvgMaskPaintingArea(fragment, absolute_offset, layer.image.clip, positioning)
                    .unwrap_or_else(|reason| {
                        std::panic::panic_any(foundation::UnsupportedLayout::new(format!(
                            "unsupported SVG mask image geometry: {reason}"
                        )))
                    });
            (positioning, clip, has_clip)
        } else {
            let positioning = MaskPositioningBox(fragment, absolute_offset, layer.image.origin);
            if layer.image.clip == BackgroundBox::kNoClip {
                let bounds = fragment
                    .GetLayoutObject()
                    .and_then(LayoutObject::PaintCssMaskBoundingBox)
                    .expect("source CSS mask bounding box");
                (
                    positioning,
                    PaintRect {
                        x: absolute_offset.x + bounds.offset.x,
                        y: absolute_offset.y + bounds.offset.y,
                        width: bounds.size.width,
                        height: bounds.size.height,
                    },
                    false,
                )
            } else {
                (
                    positioning,
                    MaskBox(fragment, absolute_offset, layer.image.clip),
                    true,
                )
            }
        };
        // Source: BoxPainterBase::PaintFillLayer clips CSS padding/content
        // mask boxes through ToPixelSnappedRect, while border-box image
        // geometry is likewise painted into BackgroundImageGeometry's
        // SnappedDestRect. Keep the clip in the same property-space pixel
        // phase as the already-snapped tile; an unsnapped clip would apply
        // fractional coverage a second time at the mask's top/left edges.
        let unsnapped_clip = clip;
        let clip = if !svg_effect_child && has_clip {
            PixelSnappedRect(&clip, pixel_snap_scale)
        } else {
            clip
        };
        let image =
            if layer.image_state == PaintMaskImageState::kReady && layer.image.shader.is_none() {
                Some(FindMaskImage(resources, layer.image.resource_id))
            } else {
                None
            };
        let image_orientation = image.map_or(image_resource::ImageOrientation::kDefault, |image| {
            if respect_image_orientation {
                image.orientation
            } else {
                image_resource::ImageOrientation::kDefault
            }
        });
        let tile_size = ResolveBackgroundTileSize(
            &layer.image,
            &positioning,
            image,
            image_orientation,
            f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom())),
        );
        let tile_geometry = ResolveBackgroundTile(&layer.image, &positioning, tile_size);
        let tile = if layer.image.shader.is_some() {
            tile_geometry.GeneratedImageTile(
                PixelSnappedRect(&tile_geometry.tile_rect, pixel_snap_scale),
                unsnapped_clip,
                clip,
            )
        } else if image.is_some() && !tile_geometry.repeat_x && !tile_geometry.repeat_y {
            // Source: background_image_geometry.cc SetNoRepeatX/Y and
            // box_painter_base.cc DrawTiledBackground. A single bitmap tile
            // paints into SnappedDestRect; keeping the unsnapped mask origin
            // here makes software playback filter the already-scaled image a
            // second time at the layout-unit phase.
            PixelSnappedRect(&tile_geometry.tile_rect, pixel_snap_scale)
        } else {
            tile_geometry.tile_rect
        };
        let bitmap_tile_scale = if let Some(image) = image {
            let (width, height) =
                image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
            Offset {
                x: tile.width / width,
                y: tile.height / height,
            }
        } else {
            tile_geometry.tile_scale
        };
        let mut resolved = DisplayMaskLayer {
            resource_id: image.map_or(0, |image| image.id),
            image_interpolation_quality,
            image_orientation,
            document_image_container_key: image.and_then(|image| {
                ResolveDocumentImageContainerKey(
                    image,
                    Size {
                        width: tile.width,
                        height: tile.height,
                    },
                    f64::from(fragment.GetLayoutObject().map_or(1.0, |object| object.StyleRef().EffectiveZoom())),
                    resources,
                    dark_color_scheme,
                )
            }),
            clip_rect: clip,
            clip_radii: if svg_effect_child {
                PaintCornerRadii::default()
            } else {
                MaskClipRadii(fragment, layer.image.clip)
            },
            has_clip,
            source_rect: image.map_or_else(
                || {
                    if layer.image.shader.is_some() {
                        // Generated images without intrinsic dimensions are
                        // created at BackgroundImageGeometry::TileSize.
                        PaintRect {
                            x: 0.0,
                            y: 0.0,
                            width: tile_size.width,
                            height: tile_size.height,
                        }
                    } else {
                        PaintRect::default()
                    }
                },
                |image| {
                    let (width, height) = image_orientation
                        .oriented_size(f64::from(image.width), f64::from(image.height));
                    PaintRect {
                        x: 0.0,
                        y: 0.0,
                        width,
                        height,
                    }
                },
            ),
            tile_rect: tile,
            repeat_x: tile_geometry.repeat_x,
            repeat_y: tile_geometry.repeat_y,
            repeat_rule_x: tile_geometry.rule_x,
            repeat_rule_y: tile_geometry.rule_y,
            tile_scale: bitmap_tile_scale,
            tile_spacing: tile_geometry.tile_spacing,
            mode: layer.mode,
            composite: layer.composite,
            ..Default::default()
        };
        if let Some(shader) = layer.image.shader.as_deref() {
            resolved.paint_shader = Some(ResolvePaintShader(
                shader,
                resources,
                Offset {
                    x: tile.x,
                    y: tile.y,
                },
                Some(Size {
                    width: tile.width,
                    height: tile.height,
                }),
            ));
            resolved.tile_rect = tile;
        }
        output.push(resolved);
    }
    output
}

// core/paint/paint_property_tree_builder.cc, UpdateEffect: mask resources
// suppress the whole element until every image has finished loading. An error
// is terminal and contributes transparent black through its retained mask layer.
// The live-style form PrePaint uses: `mask_images` are the object's mask
// layers this update already resolved (empty without a mask image).
pub fn MaskAdjustedOpacityForStyle(style: &ComputedStyle, mask_images: &[PaintMaskLayer]) -> f32 {
    if MaskSuppressesOpacity(style, mask_images) {
        0.0
    } else {
        style.Opacity()
    }
}

/// Whether the resolved mask layers suppress the element (a loading mask
/// image, or only invalid ones under backdrop-filter); see
/// `MaskAdjustedOpacityForStyle`.
pub(crate) fn MaskSuppressesOpacity(style: &ComputedStyle, mask_images: &[PaintMaskLayer]) -> bool {
    if mask_images.is_empty() {
        return false;
    }
    let any_loading = mask_images
        .iter()
        .any(|layer| layer.image_state == PaintMaskImageState::kLoading);
    let all_invalid = mask_images
        .iter()
        .all(|layer| layer.image_state != PaintMaskImageState::kReady);
    any_loading || (style.HasBackdropFilter() && all_invalid)
}

/// `MaskAdjustedOpacityForStyle` for a caller outside a property update. A
/// style without a mask image (the common case, and every scroll-only or
/// opacity-only direct update of one) reads only `Opacity()`. A masked
/// occurrence reads the suppression its last property update stored on its
/// FragmentData (`data`), as the Effect node it built holds that opacity;
/// the mask layers and their SVG resources are not rebound here. Only an
/// occurrence no update has written resolves them.
pub fn MaskAdjustedOpacityOf(
    fragment: &FragmentPaintData,
    style: &ComputedStyle,
    data: Option<&PrePaintFragmentData>,
) -> f32 {
    if !style.MaskLayers().AnyLayerHasImage() {
        return style.Opacity();
    }
    if let Some(data) = data.filter(|data| data.WasWalked()) {
        return if data.MaskSuppressesOpacity() {
            0.0
        } else {
            style.Opacity()
        };
    }
    // The mask image load states, with local SVG masks bound to the
    // LayoutSVGResourceMasker (FragmentPaintData::MaskLayers).
    MaskAdjustedOpacityForStyle(style, &fragment.MaskLayers())
}
