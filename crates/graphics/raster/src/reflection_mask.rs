use std::io;
use std::sync::Arc;

use crate::raster_commands::commands as target;
use crate::raster_commands::filter_graph::RenderReflectionMaskLayer;
use paint_input_types::paint_input::PaintReflectionMaskLayer;

use crate::convert::ToSkia;

/// Resolve Layout's selected reflection-mask sources at the Raster boundary.
/// Bitmap/image-set pixels are retained directly. A nested document (SVG)
/// mask replays the exact container record its PaintArtifact published, as
/// the other SVG image draws replay it.
pub fn CompileReflectionMaskLayers(
    layers: &[PaintReflectionMaskLayer],
) -> io::Result<Vec<RenderReflectionMaskLayer>> {
    layers
        .iter()
        .map(|layer| {
            let (resource_id, width, height, rgba, source_scale_x, source_scale_y) =
                match layer.image.as_ref() {
                    None => (0, 0, 0, Arc::default(), 1.0, 1.0),
                    Some(image) => match &image.content {
                        image_resource::PaintImageContent::Bitmap(_)
                        | image_resource::PaintImageContent::Generated(_) => (
                            image.id,
                            image.width,
                            image.height,
                            image.AcquireBitmapPixels()?,
                            1.0,
                            1.0,
                        ),
                        image_resource::PaintImageContent::Document(content) => 'document: {
                            // Source: box_reflection_utils.cc (BoxReflectionForPaintLayer)
                            // and paint_filter_builder.cc:106-168. Blink paints the
                            // mask NinePieceImage through SVGImageForContainer into
                            // the private mask PaintRecord. The container's published
                            // record is that image's current-frame record; replay it
                            // at the container size so the nine-piece source rects
                            // address it in image pixels. A container not yet
                            // published is a pending mask image: like an image
                            // that cannot render yet, it paints nothing into
                            // the mask record.
                            let published = layer
                                .document_image_container_key
                                .as_ref()
                                .or(image.document_container_key.as_ref())
                                .and_then(|key| content.exact_record_for(key));
                            let Some(published) = published else {
                                break 'document (0, 0, 0, Arc::default(), 1.0, 1.0);
                            };
                            let record = image_resource::downcast_document_paint_record::<
                                cc_paint::DocumentImagePaintRecord,
                            >(published)
                            .ok_or_else(|| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "reflection document mask record is not a cc PaintRecord",
                                )
                            })?;
                            let bitmap = crate::execution::RasterizeDocumentImageBitmap(
                                crate::execution::DocumentPaintRecord {
                                    ops: record.record.ops(),
                                    resources: record
                                        .record
                                        .resources()
                                        .map(|resources| &**resources),
                                    record_size: record.record_size,
                                },
                                image.width,
                                image.height,
                            )?;
                            (
                                image.id,
                                bitmap.width,
                                bitmap.height,
                                bitmap.rgba8,
                                1.0,
                                1.0,
                            )
                        }
                    },
                };
            Ok(RenderReflectionMaskLayer {
                resource_id,
                image_width: width,
                image_height: height,
                image_rgba: rgba,
                image_interpolation_quality: layer.image_interpolation_quality.to_skia(),
                dynamic_range_limit: layer.dynamic_range_limit.to_skia(),
                paint_shader: layer.paint_shader.as_ref().map(ToSkia::to_skia),
                clip_rect: target::PaintRect {
                    x: layer.clip_origin.x,
                    y: layer.clip_origin.y,
                    width: layer.clip_size.width,
                    height: layer.clip_size.height,
                },
                source_rect: target::PaintRect {
                    x: layer.source_origin.x * source_scale_x,
                    y: layer.source_origin.y * source_scale_y,
                    width: layer.source_size.width * source_scale_x,
                    height: layer.source_size.height * source_scale_y,
                },
                tile_rect: target::PaintRect {
                    x: layer.tile_origin.x,
                    y: layer.tile_origin.y,
                    width: layer.tile_size.width,
                    height: layer.tile_size.height,
                },
                repeat_x: layer.repeat_x,
                repeat_y: layer.repeat_y,
                tile_spacing: target::Size {
                    width: layer.tile_spacing.width,
                    height: layer.tile_spacing.height,
                },
            })
        })
        .collect()
}
