use crate::{
    adapter::{Color4f, DisplayRootSolidColorQuad, VizEngine},
    embedder::*,
    IVizEngine,
};
use std::{io, sync::Arc};
use viz_common::{
    draw_quad::{QuadMaterial, SharedQuadStateHandle},
    returned_resource::{CommandBufferNamespace, RasterSyncToken},
    shared_image::{
        RasterDumpGuid, RasterSharedImage, RasterWriteMapping, ResourcePoolMemoryDump,
        SharedImageBackend, SharedImageTracingImportance,
    },
    transferable_resource::{
        RasterResourceSource, RasterSynchronizationType, RasterTransferableResource,
    },
};
use viz_common::{raster_resource_lease::RasterResourceLease, ResourceId};

struct GpuLikeSharedImage {
    allocation: ResourceId,
    token: RasterSyncToken,
}

impl SharedImageBackend for GpuLikeSharedImage {
    fn RasterAllocationId(&self) -> ResourceId {
        self.allocation
    }

    fn creation_sync_token(&self) -> RasterSyncToken {
        self.token
    }

    fn EndImport(&self, token: &RasterSyncToken) -> RasterSyncToken {
        *token
    }

    fn UpdateDestructionSyncToken(&self, _token: &RasterSyncToken) {}

    fn OnMemoryDump(
        &self,
        _dump: &mut dyn ResourcePoolMemoryDump<RasterDumpGuid>,
        _guid: &RasterDumpGuid,
        _importance: SharedImageTracingImportance,
    ) {
    }

    fn RasterReadLease(&self) -> Option<Arc<dyn RasterResourceLease>> {
        None
    }

    fn MapRasterWrite(self: Arc<Self>) -> io::Result<Box<dyn RasterWriteMapping>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "GPU-like test image is not host mappable",
        ))
    }
}

fn frame(token: u32, damage: DeviceRect, contributing_damage: bool) -> CompositorFrame {
    let rect = DeviceRect::FromXYWH(0, 0, 10, 10);
    let mut pass = viz_common::CompositorRenderPass::default();
    pass.id = RenderPassId(1);
    pass.output_rect = rect;
    pass.damage_rect = damage;
    pass.has_damage_from_contributing_content = contributing_damage;
    let mut frame = CompositorFrame::default();
    frame.metadata.frame_token = token;
    frame.metadata.device_scale_factor = 1.0;
    frame.render_pass_list.push(Box::new(pass));
    frame
}

fn frame_with_gpu_like_resource(token: u32) -> CompositorFrame {
    let rect = DeviceRect::FromXYWH(0, 0, 10, 10);
    let child_id = ResourceId(7);
    let mut pass = viz_common::CompositorRenderPass::default();
    pass.id = RenderPassId(1);
    pass.output_rect = rect;
    pass.damage_rect = rect;
    let shared = pass.AppendSharedQuadState();
    {
        let state = pass.SharedQuadStateMutable(shared);
        state.quad_layer_rect = rect;
        state.visible_quad_layer_rect = rect;
        state.are_contents_opaque = true;
    }
    pass.quad_list.push(viz_common::draw_quad::DrawQuad {
        geometry: viz_common::draw_quad::QuadGeometry {
            shared_quad_state: Some(shared),
            rect,
            visible_rect: rect,
            needs_blending: false,
        },
        material: QuadMaterial::Tile {
            resource_id: child_id,
            tex_coord_rect: gfx::geometry::RectF::FromXYWH(0.0, 0.0, 10.0, 10.0),
            nearest_neighbor: false,
            force_anti_aliasing_off: false,
        },
    });
    let mut sync_token = RasterSyncToken::new(
        CommandBufferNamespace::GpuChannelSharedImageInterface,
        19,
        23,
    );
    sync_token.verified_flush = true;
    let shared_image = RasterSharedImage::new(Arc::new(GpuLikeSharedImage {
        allocation: ResourceId(700),
        token: sync_token,
    }));
    let mut frame = CompositorFrame::default();
    frame.metadata.frame_token = token;
    frame.metadata.device_scale_factor = 1.0;
    frame.resource_list.push(RasterTransferableResource {
        id: child_id,
        shared_image,
        source: RasterResourceSource::TileRasterTask,
        sync_token,
        synchronization_type: RasterSynchronizationType::SyncToken,
    });
    frame.render_pass_list.push(Box::new(pass));
    frame
}

#[test]
fn multiple_quads_can_export_the_same_image_but_not_conflicting_images() {
    use aggregator::ValidateFrame;

    let mut frame = frame_with_gpu_like_resource(1);
    let pass = &mut frame.render_pass_list[0];
    pass.quad_list.push(pass.quad_list[0].clone());
    frame.resource_list.push(frame.resource_list[0].clone());
    assert_eq!(ValidateFrame(&frame), Ok(()));
    let second = &mut frame.resource_list[1];
    second.shared_image = RasterSharedImage::new(Arc::new(GpuLikeSharedImage {
        allocation: ResourceId(701),
        token: second.sync_token,
    }));
    assert_eq!(
        ValidateFrame(&frame),
        Err(FrameValidationError::DuplicateResource)
    );
    frame.resource_list.clear();
    assert_eq!(
        ValidateFrame(&frame),
        Err(FrameValidationError::MissingResource)
    );
}

#[test]
fn aggregate_retains_non_host_readable_transferable_resource_for_gpu_renderer() {
    let surface = SurfaceId(70);
    let rect = DeviceRect::FromXYWH(0, 0, 10, 10);
    let mut viz = VizEngine::default();
    viz.SubmitFrame(surface, frame_with_gpu_like_resource(1))
        .unwrap();
    let output = viz
        .Aggregate(
            rect,
            &[SurfacePlacement {
                surface_id: surface,
                destination: rect,
            }],
        )
        .unwrap();
    let display_id = output
        .Frame()
        .RenderPasses()
        .iter()
        .flat_map(|pass| &pass.quad_list)
        .find_map(|quad| match quad.material {
            QuadMaterial::Tile { resource_id, .. } => Some(resource_id),
            _ => None,
        })
        .expect("aggregated tile resource");
    assert!(output.Resource(display_id).is_none());
    let resource = output
        .TransferableResource(display_id)
        .expect("GPU transferable survives aggregation");
    assert_eq!(resource.id, display_id);
    assert_eq!(resource.shared_image.RasterAllocationId(), ResourceId(700));
    assert_eq!(
        resource.sync_token.namespace_id,
        CommandBufferNamespace::GpuChannelSharedImageInterface
    );
    assert_eq!(resource.sync_token.command_buffer_id, 19);
    assert_eq!(resource.sync_token.release_count, 23);
    assert_eq!(resource.source, RasterResourceSource::TileRasterTask);
}

fn opaque_color_frame(
    token: u32,
    rect: DeviceRect,
    color: Color4f,
    background: Color4f,
) -> CompositorFrame {
    let mut pass = viz_common::CompositorRenderPass::default();
    pass.id = RenderPassId(1);
    pass.output_rect = rect;
    pass.damage_rect = rect;
    pass.has_transparent_background = false;
    let shared = pass.AppendSharedQuadState();
    {
        let state = pass.SharedQuadStateMutable(shared);
        state.quad_layer_rect = rect;
        state.visible_quad_layer_rect = rect;
        state.are_contents_opaque = true;
    }
    pass.quad_list.push(viz_common::draw_quad::DrawQuad {
        geometry: viz_common::draw_quad::QuadGeometry {
            shared_quad_state: Some(shared),
            rect,
            visible_rect: rect,
            needs_blending: false,
        },
        material: QuadMaterial::SolidColor {
            color,
            force_anti_aliasing_off: false,
        },
    });
    let mut frame = CompositorFrame::default();
    frame.metadata.frame_token = token;
    frame.metadata.device_scale_factor = 1.0;
    frame.metadata.root_background_color = background;
    frame.render_pass_list.push(Box::new(pass));
    frame
}

fn surface_frame(
    token: u32,
    damage: DeviceRect,
    child: SurfaceId,
    child_rect: DeviceRect,
) -> CompositorFrame {
    let output = DeviceRect::FromXYWH(0, 0, 30, 10);
    let mut frame = frame(token, damage, true);
    let pass = frame.render_pass_list.last_mut().unwrap();
    pass.output_rect = output;
    pass.has_transparent_background = false;
    let state = pass.AppendSharedQuadState();
    pass.AppendSurfaceQuad(
        state,
        child_rect,
        child_rect,
        true,
        VizEngine::RuntimeSurfaceRange(child),
        Color4f {
            red: 0.25,
            green: 0.5,
            blue: 0.75,
            alpha: 1.0,
        },
        true,
        false,
        true,
    );
    frame
}

#[test]
fn nested_surface_merges_with_clip_and_restores_backing_when_merge_is_disabled() {
    let parent = SurfaceId(10);
    let child = SurfaceId(11);
    let output = DeviceRect::FromXYWH(0, 0, 30, 10);
    let bounds = DeviceRect::FromXYWH(0, 0, 10, 10);
    let placement = SurfacePlacement {
        surface_id: parent,
        destination: output,
    };
    let mut viz = VizEngine::default();
    let white = Color4f {
        red: 1.,
        green: 1.,
        blue: 1.,
        alpha: 1.,
    };
    let mut content = opaque_color_frame(1, bounds, white, white);
    content.render_pass_list[0].shared_quad_state_list[0].clip_rect =
        Some(DeviceRect::FromXYWH(2, 0, 8, 10));
    viz.SubmitFrame(child, content).unwrap();
    let embed = |token| {
        let mut frame = surface_frame(token, output, child, bounds);
        let state = &mut frame.render_pass_list[0].shared_quad_state_list[0];
        state
            .quad_to_target_transform
            .transform_mut()
            .PostTranslate(5., 0.);
        state.clip_rect = Some(DeviceRect::FromXYWH(5, 0, 6, 10));
        frame
    };
    viz.SubmitFrame(parent, embed(1)).unwrap();
    let merged = viz.Aggregate(output, &[placement]).unwrap();
    assert_eq!(merged.Frame().RenderPasses().len(), 1);
    let root = &merged.Frame().RenderPasses()[0];
    let quad = &root.quad_list[0];
    assert!(matches!(quad.material, QuadMaterial::SolidColor { .. }));
    let state = &root.shared_quad_state_list[quad.geometry.shared_quad_state.unwrap().Index()];
    assert_eq!(state.clip_rect, Some(DeviceRect::FromXYWH(7, 0, 4, 10)));
    assert_eq!(state.quad_to_target_transform.as_source().rc(0, 3), 5.);
    viz.DidDraw(merged);

    let mut separate = embed(2);
    let QuadMaterial::Surface { allow_merge, .. } =
        &mut separate.render_pass_list[0].quad_list[0].material
    else {
        unreachable!()
    };
    *allow_merge = false;
    viz.SubmitFrame(parent, separate).unwrap();
    let restored = viz.Aggregate(output, &[placement]).unwrap();
    assert_eq!(restored.Frame().RenderPasses().len(), 2);
    let backing = &restored.Frame().RenderPasses()[0];
    assert_eq!(backing.DamageRect(), bounds);
    assert!(backing.has_damage_from_contributing_content);
}

#[test]
fn nested_surface_quad_resolves_to_child_pass_and_propagates_damage() {
    let parent = SurfaceId(10);
    let child = SurfaceId(11);
    let child_rect = DeviceRect::FromXYWH(5, 0, 20, 10);
    let placement = SurfacePlacement {
        surface_id: parent,
        destination: DeviceRect::FromXYWH(0, 0, 30, 10),
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(child, frame(1, DeviceRect::FromXYWH(0, 0, 10, 10), true))
        .unwrap();
    viz.SubmitFrame(
        parent,
        surface_frame(1, DeviceRect::FromXYWH(0, 0, 30, 10), child, child_rect),
    )
    .unwrap();
    let initial = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 30, 10), &[placement])
        .unwrap();
    assert!(initial.Frame().RenderPasses().iter().any(|pass| {
        pass.quad_list
            .iter()
            .any(|quad| matches!(quad.material, QuadMaterial::CompositorRenderPass { .. }))
    }));
    assert!(initial.Frame().RenderPasses().iter().all(|pass| {
        pass.quad_list
            .iter()
            .all(|quad| !matches!(quad.material, QuadMaterial::Surface { .. }))
    }));
    viz.DidDraw(initial);

    viz.SubmitFrame(child, frame(2, DeviceRect::FromXYWH(0, 0, 2, 5), true))
        .unwrap();
    let next = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 30, 10), &[placement])
        .unwrap();
    assert_eq!(next.OutputDamageRect(), DeviceRect::FromXYWH(5, 0, 4, 5));
    // This parent may be an intermediate pass in the window tree.
    // A nonempty output rect alone does not invalidate a cached backing.
    assert!(
        next.Frame()
            .RenderPasses()
            .last()
            .unwrap()
            .has_damage_from_contributing_content
    );
    viz.DidDraw(next);
    let idle = viz.Aggregate(placement.destination, &[placement]).unwrap();
    assert!(
        !idle
            .Frame()
            .RenderPasses()
            .last()
            .unwrap()
            .has_damage_from_contributing_content
    );
}

#[test]
fn missing_nested_surface_emits_default_background_quad() {
    let parent = SurfaceId(20);
    let missing = SurfaceId(21);
    let placement = SurfacePlacement {
        surface_id: parent,
        destination: DeviceRect::FromXYWH(0, 0, 30, 10),
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(
        parent,
        surface_frame(
            1,
            DeviceRect::FromXYWH(0, 0, 30, 10),
            missing,
            DeviceRect::FromXYWH(5, 0, 20, 10),
        ),
    )
    .unwrap();
    let output = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 30, 10), &[placement])
        .unwrap();
    assert!(output.Frame().RenderPasses().iter().any(|pass| {
        pass.quad_list.iter().any(|quad| {
            matches!(
                quad.material,
                QuadMaterial::SolidColor { color, .. }
                    if color == Color4f {
                        red: 0.25,
                        green: 0.5,
                        blue: 0.75,
                        alpha: 1.0,
                    }
            )
        })
    }));
}

#[test]
fn late_video_surface_in_runtime_namespaces_replaces_missing_background() {
    let parent = SurfaceId(1_u64 << 63);
    let child = SurfaceId(1_u64 << 32);
    let child_rect = DeviceRect::FromXYWH(5, 0, 20, 10);
    let placement = SurfacePlacement {
        surface_id: parent,
        destination: DeviceRect::FromXYWH(0, 0, 30, 10),
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(
        parent,
        surface_frame(1, DeviceRect::FromXYWH(0, 0, 30, 10), child, child_rect),
    )
    .unwrap();
    let missing = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 30, 10), &[placement])
        .unwrap();
    assert!(missing.Frame().RenderPasses().iter().any(|pass| {
        pass.quad_list
            .iter()
            .any(|quad| matches!(quad.material, QuadMaterial::SolidColor { .. }))
    }));
    viz.DidDraw(missing);

    viz.SubmitFrame(child, frame(1, DeviceRect::FromXYWH(0, 0, 10, 10), true))
        .unwrap();
    let resolved = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 30, 10), &[placement])
        .unwrap();
    assert!(resolved.Frame().RenderPasses().iter().any(|pass| {
        pass.quad_list
            .iter()
            .any(|quad| matches!(quad.material, QuadMaterial::CompositorRenderPass { .. }))
    }));
}

#[test]
fn retiring_embedded_surfaces_releases_active_and_pending_registrations() {
    let mut viz = VizEngine::default();
    let rect = DeviceRect::FromXYWH(0, 0, 10, 10);
    let output = DeviceRect::FromXYWH(0, 0, 30, 10);
    let mut previous_pass = None;
    for parent_first in [true, false] {
        let (parent, child, next) = (SurfaceId(1), SurfaceId(2), SurfaceId(3));
        viz.SubmitFrame(child, frame(1, rect, true)).unwrap();
        viz.SubmitFrame(parent, surface_frame(1, output, child, rect))
            .unwrap();
        viz.SetRootSurface(parent);
        // Destroy and immediately reuse both public IDs, without an intervening
        // aggregate. New producers must not inherit the old pass backings.
        let drawn = viz
            .Aggregate(
                output,
                &[SurfacePlacement {
                    surface_id: parent,
                    destination: output,
                }],
            )
            .unwrap();
        let pass = drawn.Frame().RenderPasses()[0].id;
        assert_ne!(previous_pass, Some(pass));
        previous_pass = Some(pass);
        viz.DidDraw(drawn);
        let mut pending = surface_frame(2, output, next, rect);
        pending.metadata.deadline.deadline_in_frames = 1;
        pending
            .metadata
            .activation_dependencies
            .push(VizEngine::RuntimeSurfaceId(next));
        viz.SubmitFrame(parent, pending).unwrap();
        assert!(viz.HasActiveFrame(parent));
        let order = if parent_first {
            [parent, child]
        } else {
            [child, parent]
        };
        for id in order {
            viz.DestroySurface(id).unwrap();
        }
        for id in [parent, child, next] {
            assert!(!viz.HasActiveFrame(id));
            assert!(viz.DestroySurface(id).is_none());
        }
    }
}

#[test]
fn active_video_surface_satisfies_parent_activation_dependency() {
    let parent = SurfaceId(1_u64 << 63);
    let child = SurfaceId(1_u64 << 32);
    let placement = SurfacePlacement {
        surface_id: parent,
        destination: DeviceRect::FromXYWH(0, 0, 30, 10),
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(child, frame(1, DeviceRect::FromXYWH(0, 0, 10, 10), true))
        .unwrap();
    let mut parent_frame = surface_frame(
        1,
        DeviceRect::FromXYWH(0, 0, 30, 10),
        child,
        DeviceRect::FromXYWH(5, 0, 20, 10),
    );
    parent_frame
        .metadata
        .activation_dependencies
        .push(VizEngine::RuntimeSurfaceId(child));
    viz.SubmitFrame(parent, parent_frame).unwrap();
    assert!(viz.HasActiveFrame(parent));
    let output = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 30, 10), &[placement])
        .unwrap();
    assert!(output.Frame().RenderPasses().iter().any(|pass| {
        pass.quad_list
            .iter()
            .any(|quad| matches!(quad.material, QuadMaterial::CompositorRenderPass { .. }))
    }));
}

#[test]
fn drawn_surface_damage_is_not_replayed_when_another_surface_updates() {
    let first = SurfaceId(1);
    let second = SurfaceId(2);
    let placement = |surface_id, x| SurfacePlacement {
        surface_id,
        destination: DeviceRect::FromXYWH(x, 0, 10, 10),
    };
    let mut viz = VizEngine::default();
    let full_damage = DeviceRect::FromXYWH(0, 0, 10, 10);
    viz.SubmitFrame(first, frame(1, full_damage, true)).unwrap();
    let initial = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 20, 10), &[placement(first, 0)])
        .unwrap();
    // The partial root and the materialized display root each draw the
    // damaged pixels; the latter also owns the uncovered output gutter.
    assert_eq!(initial.DamagePixels(), 200);
    viz.DidDraw(initial);

    viz.SubmitFrame(second, frame(1, full_damage, true))
        .unwrap();
    let next = viz
        .Aggregate(
            DeviceRect::FromXYWH(0, 0, 20, 10),
            &[placement(first, 0), placement(second, 10)],
        )
        .unwrap();
    assert_eq!(next.DamagePixels(), 200);
    assert_eq!(
        next.Frame().SurfaceDamageRects(),
        &[DeviceRect::FromXYWH(10, 0, 10, 10)]
    );
    assert!(!next.Frame().RenderPasses()[0].has_damage_from_contributing_content);
    assert!(next.Frame().RenderPasses()[1].has_damage_from_contributing_content);
}

#[test]
fn contributing_content_flag_preserves_partial_damage() {
    let surface = SurfaceId(1);
    let placement = SurfacePlacement {
        surface_id: surface,
        destination: DeviceRect::FromXYWH(0, 0, 10, 10),
    };
    let full_damage = DeviceRect::FromXYWH(0, 0, 10, 10);
    let partial_damage = DeviceRect::FromXYWH(0, 0, 2, 10);
    let mut viz = VizEngine::default();
    viz.SubmitFrame(surface, frame(1, full_damage, false))
        .unwrap();
    let initial = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 10, 10), &[placement])
        .unwrap();
    viz.DidDraw(initial);

    viz.SubmitFrame(surface, frame(2, partial_damage, true))
        .unwrap();
    let output = viz
        .Aggregate(DeviceRect::FromXYWH(0, 0, 10, 10), &[placement])
        .unwrap();
    assert_eq!(output.DamagePixels(), 20);
    assert_eq!(output.Frame().SurfaceDamageRects(), &[partial_damage]);
    assert_eq!(output.OutputDamageRects(), &[partial_damage]);
}

#[test]
fn removing_overlaid_root_surface_damages_the_root_below_it() {
    let document = SurfaceId(1);
    let popup = SurfaceId(2);
    let destination = DeviceRect::FromXYWH(0, 0, 10, 10);
    let placement = |surface_id| SurfacePlacement {
        surface_id,
        destination,
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(document, frame(1, destination, true))
        .unwrap();
    viz.SubmitFrame(popup, frame(1, destination, true)).unwrap();
    let initial = viz
        .Aggregate(destination, &[placement(document), placement(popup)])
        .unwrap();
    viz.DidDraw(initial);
    viz.DestroySurface(popup).unwrap();

    let output = viz.Aggregate(destination, &[placement(document)]).unwrap();
    assert_eq!(output.DamagePixels(), 100);
    assert_eq!(output.Frame().SurfaceDamageRects(), &[destination]);
    assert_eq!(output.OutputDamageRects(), &[destination]);
    assert_eq!(output.Frame().RenderPasses()[0].DamageRect(), destination);
}

#[test]
fn fallback_gutter_still_materializes_one_display_root() {
    let toolbar = SurfaceId(31);
    let content = SurfaceId(32);
    let child_rect = DeviceRect::FromXYWH(0, 0, 10, 10);
    let output_rect = DeviceRect::FromXYWH(0, 0, 30, 10);
    let background = Color4f {
        red: 0.125,
        green: 0.25,
        blue: 0.5,
        alpha: 1.0,
    };
    let foreground = Color4f {
        red: 0.75,
        green: 0.5,
        blue: 0.25,
        alpha: 1.0,
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(
        toolbar,
        opaque_color_frame(1, child_rect, foreground, background),
    )
    .unwrap();
    viz.SubmitFrame(
        content,
        opaque_color_frame(1, child_rect, foreground, Color4f::default()),
    )
    .unwrap();

    let aggregate = viz
        .Aggregate(
            output_rect,
            &[
                SurfacePlacement {
                    surface_id: toolbar,
                    destination: child_rect,
                },
                SurfacePlacement {
                    surface_id: content,
                    destination: DeviceRect::FromXYWH(10, 0, 10, 10),
                },
            ],
        )
        .unwrap();

    assert_eq!(aggregate.roots().len(), 1);
    assert_eq!(aggregate.roots()[0].destination, output_rect);
    assert_eq!(aggregate.Frame().RenderPasses().len(), 1);
    let display_root = &aggregate.Frame().RenderPasses()[0];
    assert_eq!(display_root.OutputRect(), output_rect);
    assert!(display_root.quad_list.iter().any(|quad| {
        quad.geometry.rect == output_rect
            && matches!(quad.material, QuadMaterial::SolidColor { color, .. } if color == background)
    }));
}

#[test]
fn browser_root_backdrops_are_behind_surfaces_and_keep_front_to_back_order() {
    let toolbar = SurfaceId(35);
    let child_rect = DeviceRect::FromXYWH(0, 0, 10, 10);
    let output_rect = DeviceRect::FromXYWH(0, 0, 20, 10);
    let child_color = Color4f {
        red: 0.9,
        green: 0.8,
        blue: 0.7,
        alpha: 1.0,
    };
    let border = Color4f {
        red: 0.1,
        green: 0.2,
        blue: 0.3,
        alpha: 1.0,
    };
    let navigation = Color4f {
        red: 0.4,
        green: 0.5,
        blue: 0.6,
        alpha: 1.0,
    };
    let tabstrip = Color4f {
        red: 0.7,
        green: 0.6,
        blue: 0.5,
        alpha: 1.0,
    };
    let background = Color4f {
        red: 1.0,
        green: 1.0,
        blue: 1.0,
        alpha: 1.0,
    };
    let root = DisplayRootFrame {
        background_color: background,
        solid_color_quads: vec![
            DisplayRootSolidColorQuad {
                destination: DeviceRect::FromXYWH(0, 8, 20, 2),
                color: border,
            },
            DisplayRootSolidColorQuad {
                destination: DeviceRect::FromXYWH(0, 4, 20, 6),
                color: navigation,
            },
            DisplayRootSolidColorQuad {
                destination: DeviceRect::FromXYWH(0, 0, 20, 4),
                color: tabstrip,
            },
        ],
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(
        toolbar,
        opaque_color_frame(1, child_rect, child_color, child_color),
    )
    .unwrap();

    let aggregate = viz
        .AggregateWithDisplayRoot(
            output_rect,
            &[SurfacePlacement {
                surface_id: toolbar,
                destination: child_rect,
            }],
            &root,
        )
        .unwrap();
    let display_root = aggregate.Frame().RenderPasses().last().unwrap();
    let solid_colors = display_root
        .quad_list
        .iter()
        .filter_map(|quad| match &quad.material {
            QuadMaterial::SolidColor { color, .. } => Some(*color),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(solid_colors[0], child_color);
    assert_eq!(
        &solid_colors[solid_colors.len() - 4..],
        &[border, navigation, tabstrip, background]
    );
}

#[test]
fn transparent_surface_merges_into_browser_root_without_an_intermediate_pass() {
    let toolbar = SurfaceId(37);
    let rect = DeviceRect::FromXYWH(0, 0, 20, 10);
    let foreground = Color4f {
        red: 0.2,
        green: 0.3,
        blue: 0.4,
        alpha: 0.5,
    };
    let background = Color4f {
        red: 1.0,
        green: 1.0,
        blue: 1.0,
        alpha: 1.0,
    };
    let mut frame = opaque_color_frame(1, rect, foreground, Color4f::default());
    let pass = &mut frame.render_pass_list[0];
    pass.has_transparent_background = true;
    pass.SharedQuadStateMutable(SharedQuadStateHandle::FromIndex(0))
        .are_contents_opaque = false;
    pass.quad_list[0].geometry.needs_blending = true;

    let mut viz = VizEngine::default();
    viz.SubmitFrame(toolbar, frame).unwrap();
    let aggregate = viz
        .AggregateWithDisplayRoot(
            rect,
            &[SurfacePlacement {
                surface_id: toolbar,
                destination: rect,
            }],
            &DisplayRootFrame {
                background_color: background,
                solid_color_quads: vec![DisplayRootSolidColorQuad {
                    destination: DeviceRect::FromXYWH(0, 0, 5, 10),
                    color: background,
                }],
            },
        )
        .unwrap();

    assert_eq!(aggregate.Frame().RenderPasses().len(), 1);
    let display_root = &aggregate.Frame().RenderPasses()[0];
    assert!(matches!(
        display_root.quad_list[0].material,
        QuadMaterial::SolidColor { color, .. } if color == foreground
    ));
    assert!(display_root.quad_list[0].geometry.needs_blending);
    let state = display_root.quad_list[0]
        .geometry
        .shared_quad_state
        .expect("merged toolbar quad keeps its shared state");
    assert!(!display_root.SharedQuadStates()[state.Index()].are_contents_opaque);
}

#[test]
fn changing_browser_root_backdrop_damages_retained_output() {
    let toolbar = SurfaceId(36);
    let output_rect = DeviceRect::FromXYWH(0, 0, 10, 10);
    let placement = SurfacePlacement {
        surface_id: toolbar,
        destination: output_rect,
    };
    let background = Color4f {
        red: 1.0,
        green: 1.0,
        blue: 1.0,
        alpha: 1.0,
    };
    let root = |red| DisplayRootFrame {
        background_color: background,
        solid_color_quads: vec![DisplayRootSolidColorQuad {
            destination: DeviceRect::FromXYWH(0, 0, 10, 4),
            color: Color4f {
                red,
                green: 0.25,
                blue: 0.5,
                alpha: 1.0,
            },
        }],
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(
        toolbar,
        opaque_color_frame(1, output_rect, background, background),
    )
    .unwrap();
    let initial = viz
        .AggregateWithDisplayRoot(output_rect, &[placement], &root(0.25))
        .unwrap();
    viz.DidDraw(initial);

    let changed = viz
        .AggregateWithDisplayRoot(output_rect, &[placement], &root(0.75))
        .unwrap();
    assert_eq!(changed.OutputDamageRects(), &[output_rect]);
    assert_eq!(
        changed.Frame().RenderPasses().last().unwrap().DamageRect(),
        output_rect
    );
}

#[test]
fn unmergeable_surface_is_referenced_by_display_root() {
    let surface = SurfaceId(41);
    let child_rect = DeviceRect::FromXYWH(0, 0, 10, 10);
    let output_rect = DeviceRect::FromXYWH(0, 0, 20, 10);
    let color = Color4f {
        red: 0.2,
        green: 0.4,
        blue: 0.6,
        alpha: 1.0,
    };
    let mut child = opaque_color_frame(1, child_rect, color, color);
    child.render_pass_list[0].cache_render_pass = true;
    let mut viz = VizEngine::default();
    viz.SubmitFrame(surface, child).unwrap();

    let aggregate = viz
        .Aggregate(
            output_rect,
            &[SurfacePlacement {
                surface_id: surface,
                destination: child_rect,
            }],
        )
        .unwrap();

    assert_eq!(aggregate.roots().len(), 1);
    assert_eq!(aggregate.roots()[0].destination, output_rect);
    assert_eq!(aggregate.Frame().RenderPasses().len(), 2);
    let display_root = aggregate.Frame().RenderPasses().last().unwrap();
    assert!(display_root
        .quad_list
        .iter()
        .any(|quad| { matches!(quad.material, QuadMaterial::CompositorRenderPass { .. }) }));

    // A browser resize changes the root backdrop and clip while the
    // renderer still supplies the previous Surface. Reuse its backing.
    let child_pass = aggregate.Frame().RenderPasses()[0].RenderPassId();
    viz.DidDraw(aggregate);
    let placement = SurfacePlacement {
        surface_id: surface,
        destination: child_rect,
    };
    for width in [17, 25] {
        let output = DeviceRect::FromXYWH(0, 0, width, 10);
        let root = DisplayRootFrame {
            background_color: color,
            solid_color_quads: vec![DisplayRootSolidColorQuad {
                destination: DeviceRect::FromXYWH(0, 0, width, 2),
                color,
            }],
        };
        let resized = viz
            .AggregateWithDisplayRoot(output, &[placement], &root)
            .unwrap();
        let passes = resized.Frame().RenderPasses();
        assert_eq!(passes[0].RenderPassId(), child_pass);
        assert!(passes[0].DamageRect().IsEmpty());
        assert!(!passes[0].has_damage_from_contributing_content);
        assert_eq!(passes[1].DamageRect(), output);
        assert_eq!(resized.OutputDamageRects(), &[output]);
        viz.DidDraw(resized);
    }
}

#[test]
fn shrinking_fallback_damages_newly_exposed_gutter() {
    let surface = SurfaceId(51);
    let frame_rect = DeviceRect::FromXYWH(0, 0, 20, 10);
    let output_rect = frame_rect;
    let color = Color4f {
        red: 0.3,
        green: 0.4,
        blue: 0.5,
        alpha: 1.0,
    };
    let mut viz = VizEngine::default();
    viz.SubmitFrame(surface, opaque_color_frame(1, frame_rect, color, color))
        .unwrap();
    let initial = viz
        .Aggregate(
            output_rect,
            &[SurfacePlacement {
                surface_id: surface,
                destination: frame_rect,
            }],
        )
        .unwrap();
    viz.DidDraw(initial);

    let aggregate = viz
        .Aggregate(
            output_rect,
            &[SurfacePlacement {
                surface_id: surface,
                destination: DeviceRect::FromXYWH(0, 0, 10, 10),
            }],
        )
        .unwrap();

    assert_eq!(aggregate.OutputDamageRects(), &[output_rect]);
    assert_eq!(
        aggregate
            .Frame()
            .RenderPasses()
            .last()
            .unwrap()
            .DamageRect(),
        output_rect
    );
}

// A copy used to construct its own default aggregator, bypassing the
// selection. Reject exactly one resolution and verify the visible frame's
// history and draw receipt survive both failed and successful copies.
#[test]
fn copy_and_display_use_the_selected_children_with_separate_histories() {
    use std::{cell::Cell, rc::Rc};

    struct Resolver {
        reject: Rc<Cell<Option<u64>>>,
        calls: Rc<Cell<usize>>,
    }
    impl IFrameResolutionEngine for Resolver {
        fn Resolve<'a>(
            &self,
            id: CoreSurfaceId,
            frame: &'a FrameData,
            previous_index: u32,
            previous_root: Option<u64>,
        ) -> Result<ResolvedFrameData<'a>, FrameValidationError> {
            self.calls.set(self.calls.get() + 1);
            if self.reject.get() == Some(frame.submission) {
                self.reject.set(None);
                return Err(FrameValidationError::MissingResource);
            }
            FrameResolutionEngine.Resolve(id, frame, previous_index, previous_root)
        }
    }

    #[derive(Default)]
    struct Damage {
        inner: DisplayDamageEngine,
        drawn: Rc<Cell<u32>>,
    }
    impl IDisplayDamageEngine for Damage {
        fn SetNewRootSurface(&mut self, id: CoreSurfaceId) {
            self.inner.SetNewRootSurface(id);
        }
        fn SetRootFrameMissing(&mut self, missing: bool) {
            self.inner.SetRootFrameMissing(missing);
        }
        fn UpdateFrame(
            &mut self,
            id: CoreSurfaceId,
            frame: &CompositorFrame,
            previous: Option<&CompositorFrame>,
        ) -> SurfaceDamageState {
            self.inner.UpdateFrame(id, frame, previous)
        }
        fn Damage(
            &self,
            id: CoreSurfaceId,
            pass: RenderPassId,
            fallback: DeviceRect,
        ) -> DeviceRect {
            self.inner.Damage(id, pass, fallback)
        }
        fn IsDamageContinuous(&self, id: CoreSurfaceId) -> bool {
            self.inner.IsDamageContinuous(id)
        }
        fn DidFinishFrame(&mut self, id: CoreSurfaceId) {
            self.drawn.set(self.drawn.get() + 1);
            self.inner.DidFinishFrame(id);
        }
        fn OnSurfaceMarkedForDestruction(&mut self, id: CoreSurfaceId) {
            self.inner.OnSurfaceMarkedForDestruction(id);
        }
    }

    let reject = Rc::new(Cell::new(None));
    let calls = Rc::new(Cell::new(0));
    let damage = Damage::default();
    let drawn = damage.drawn.clone();
    let mut viz: Box<dyn IVizEngine> = Box::new(VizEngine::new(
        Box::new(SurfaceEngine::new(Box::new(damage))),
        Box::new(SurfaceAggregationEngine::new(Box::new(Resolver {
            reject: reject.clone(),
            calls: calls.clone(),
        }))),
    ));
    let id = SurfaceId(41);
    let full = DeviceRect::FromXYWH(0, 0, 10, 10);
    let thumb = DeviceRect::FromXYWH(0, 0, 4, 4);
    let partial = DeviceRect::FromXYWH(2, 1, 3, 5);
    let placements = [SurfacePlacement {
        surface_id: id,
        destination: full,
    }];
    let first = viz
        .SubmitFrame(id, frame(1, full, false))
        .unwrap()
        .submission;
    let initial = viz.Aggregate(full, &placements).unwrap();
    assert_eq!(calls.get(), 1);
    let pass = initial.Frame().RenderPasses()[0].id;
    viz.DidDraw(initial);
    let stale = viz.Aggregate(full, &placements).unwrap();
    let second = viz
        .SubmitFrame(id, frame(2, partial, true))
        .unwrap()
        .submission;
    assert_ne!(first, second);
    assert!(viz.PresentationFrames(&stale).is_empty());
    viz.DidDraw(stale);
    reject.set(Some(second));
    assert!(viz
        .AggregateForCopy(id, thumb)
        .unwrap()
        .submissions()
        .is_empty());
    assert_eq!(
        viz.AggregateForCopy(id, thumb).unwrap().submissions(),
        &[(id, second)]
    );
    assert_eq!(drawn.get(), 1);
    let display = viz.Aggregate(full, &placements).unwrap();
    assert_eq!(display.Frame().RenderPasses()[0].id, pass);
    assert_eq!(display.OutputDamageRects(), &[partial]);
    assert_eq!(viz.PresentationFrames(&display)[0].submission, second);
    viz.DidDraw(display);
    assert_eq!(drawn.get(), 2);

    let root = DisplayRootFrame {
        background_color: Color4f::default(),
        solid_color_quads: vec![],
    };
    reject.set(Some(second));
    assert!(viz
        .AggregateWithDisplayRoot(full, &placements, &root)
        .unwrap()
        .submissions()
        .is_empty());
    assert_eq!(
        viz.AggregateWithDisplayRoot(full, &placements, &root)
            .unwrap()
            .submissions(),
        &[(id, second)]
    );

    // A one-shot rejection of an embedded frame during prewalk must hold
    // during pass copying. Only the next aggregation can retry it.
    let parent = SurfaceId(42);
    let bounds = DeviceRect::FromXYWH(0, 0, 30, 10);
    let parent_submission = viz
        .SubmitFrame(parent, surface_frame(1, bounds, id, full))
        .unwrap()
        .submission;
    reject.set(Some(second));
    calls.set(0);
    let missing = viz.AggregateForCopy(parent, bounds).unwrap();
    assert_eq!(calls.get(), 2);
    assert_eq!(missing.submissions(), &[(parent, parent_submission)]);
    calls.set(0);
    let nested = viz.AggregateForCopy(parent, bounds).unwrap();
    assert_eq!(calls.get(), 2);
    assert_eq!(nested.submissions().len(), 2);
    assert!(nested.submissions().contains(&(id, second)));
}
