//! Lowering checks that need the main paint services (moved with cc/paint
//! out of this crate; the lowering itself is cc_paint's).
use super::*;
use crate::runtime::main_paint_config::{PaintFeatureValues, SkiaPaintDiagnostics};
use paint_artifact::paint_op::PaintOpType as N;
use paint_artifact::PaintRect;
use std::sync::Arc;

/// The record over an op-only fixture's whole op stream (the fixtures have
/// no chunks, so PaintArtifact::GetPaintRecord would convert nothing).
fn record_over_ops(artifact: &paint::artifact::PaintArtifact) -> cc_paint::PaintRecord {
    cc_paint::PaintRecord::new(
        Arc::clone(&artifact.items),
        artifact.resources.clone(),
        Arc::clone(&artifact.image_content_revisions),
        0..artifact.items.len(),
    )
    .expect("a recording covers its own ops")
}

#[test]
fn lowering_retains_prepaint_canonical_filter_owner() {
    let owner = memory_allocator::MemoryAllocator::new("CompositorPaint");
    let services = crate::runtime::paint::NewMainPaintServicesIn(
        PaintFeatureValues {
            cc_slimming: false,
            singular_transform_fix: false,
            merge_fixed_layers: false,
            merge_sticky_layers: false,
            xr_hit_testing: false,
            opaque_solid_color_layers_only: false,
            raster_inducing_scroll: false,
            scrolling_contents_cull_rect: false,
            remove_scroll_node_workaround: false,
            selection_edge_visibility_uses_full_edge: false,
            canvas_draw_element: false,
            expensive_dchecks: false,
            paint_under_invalidation_checking: false,
            layer_merge_distance_limit: 0,
        },
        SkiaPaintDiagnostics {
            trace: false,
            verbose_level: 0,
            histogram: false,
        },
        owner.clone(),
    )
    .unwrap();
    let canonical_filters =
        paint_artifact::property_filter_operations::PropertyFilterOperations::Ready {
            operations: paint_artifact::cc::paint::filter_operations::FilterOperations::new(vec![
                paint_artifact::cc::paint::filter_operation::FilterOperation::CreateOpacityFilter(0.5),
            ]),
            origin_tainted: false,
        };
    let mut artifact = paint::artifact::PaintArtifact::default();
    artifact.items = Arc::new(vec![PaintOp {
        r#type: N::kSaveLayerFilter,
        canonical_filters,
        ..PaintOp::default()
    }].into());

    let lowered = LowerPaintRecord(record_over_ops(&artifact), services.PaintValues());
    let [CpuPaintOp::Atom(source)] = lowered.as_slice() else {
        panic!("filter item must remain a native source lease");
    };
    assert_eq!(source.op().canonical_filters.len(), 1);

    // Releasing the recording moves its allocation. A shared lease keeps it
    // alive while the recorder starts a second buffer with the same owner.
    let mut recorder = cc_paint::CpuPaintOpBuffer::new(services.PaintValues());
    for op in lowered {
        recorder.push(op);
    }
    let bytes = recorder.allocation_capacity();
    assert_eq!(owner.stats().unwrap().live_bytes, bytes);
    let record = recorder.ReleaseAsRecord();
    let retained = record.clone();
    let recorded = owner.stats().unwrap().live_bytes;
    assert!(recorded > bytes);
    drop(record);
    assert_eq!(owner.stats().unwrap().live_bytes, recorded);
    recorder.push(CpuPaintOp::Noop);
    assert_eq!(owner.stats().unwrap().live_bytes, recorded + recorder.allocation_capacity());
    drop(retained);
    assert_eq!(owner.stats().unwrap().live_bytes, recorder.allocation_capacity());
    drop(recorder);
    assert_eq!(owner.stats().unwrap().live_bytes, 0);
}

#[test]
fn equal_wavy_geometry_and_color_reuse_the_cached_tile_record() {
    let services = crate::runtime::paint::NewMainPaintServices(
        PaintFeatureValues {
            cc_slimming: false,
            singular_transform_fix: false,
            merge_fixed_layers: false,
            merge_sticky_layers: false,
            xr_hit_testing: false,
            opaque_solid_color_layers_only: false,
            raster_inducing_scroll: false,
            scrolling_contents_cull_rect: false,
            remove_scroll_node_workaround: false,
            selection_edge_visibility_uses_full_edge: false,
            canvas_draw_element: false,
            expensive_dchecks: false,
            paint_under_invalidation_checking: false,
            layer_merge_distance_limit: 0,
        },
        SkiaPaintDiagnostics {
            trace: false,
            verbose_level: 0,
            histogram: false,
        },
    )
    .unwrap();
    let op = PaintOp {
        r#type: N::kStrokeWavyLine,
        rect: PaintRect {
            width: 40.0,
            ..PaintRect::default()
        },
        decoration_thickness: 2.0,
        ..PaintOp::default()
    };
    let mut artifact = paint::artifact::PaintArtifact::default();
    artifact.items = Arc::new(vec![op.clone(), op].into());
    let lowered = LowerPaintRecord(record_over_ops(&artifact), services.PaintValues());
    let records: Vec<_> = lowered
        .iter()
        .filter_map(|op| {
            let CpuPaintOp::DrawRect(_, flags) = op else {
                return None;
            };
            let CpuPaintShader::PaintRecord {
                record: CpuPaintRecord::Buffer(buffer),
                ..
            } = flags.shader.as_deref()?
            else {
                return None;
            };
            Some(buffer)
        })
        .collect();
    assert_eq!(records.len(), 2);
    assert!(Arc::ptr_eq(records[0], records[1]));
}
