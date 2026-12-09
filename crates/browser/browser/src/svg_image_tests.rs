use std::{sync::Arc, time::Duration};

use image_resource::{
    ContainerKey, DocumentImageDecoder, DocumentImageEffect, DocumentImageMutation,
};

const ANIMATED_SVG: &[u8] = br#"
<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
  <style>
    @keyframes move { from { transform: translateX(0px); } to { transform: translateX(20px); } }
    rect { animation: move 1s linear infinite; fill: rgb(255, 0, 0); }
  </style>
  <rect width="16" height="16"/>
</svg>
"#;

const TURBULENCE_FILTER_SVG: &[u8] = br#"
<svg xmlns="http://www.w3.org/2000/svg" width="160" height="160">
  <filter id="noise">
    <feTurbulence type="fractalNoise" baseFrequency=".8" numOctaves="3"/>
  </filter>
  <rect width="160" height="160" filter="url(#noise)"/>
</svg>
"#;

#[test]
fn document_image_svg_filter_uses_the_svg_visual_reference_box() {
    crate::test_thread::run(|| {
        let registry = crate::CreateLayoutRegistry();
        let mut decoder = crate::CreateSVGImageDecoder(&registry);
        let container = ContainerKey::new(160, 160, 1.0, 1.0);
        let created = decoder
            .create(
                29,
                Arc::from(TURBULENCE_FILTER_SVG),
                "image/svg+xml",
                &container,
            )
            .unwrap();
        let record = paint::artifact::downcast_document_paint_record::<
            paint::artifact::DocumentPaintArtifactRecord,
        >(&created.initial_frame.record)
        .unwrap();
        // PaintArtifact::GetPaintRecord opens the Filter effect node as a
        // filter layer around the chunks it applies to.
        let filter = record
            .record
            .ops()
            .iter()
            .find(|item| item.r#type == paint::artifact::DisplayItemType::kSaveLayerFilter)
            .expect("the SVG reference filter produces a filter display item");
        assert!(
            !filter.canonical_filters.is_empty(),
            "a non-empty SVG visual rect must lower the reference filter"
        );
    });
}

#[test]
fn document_image_timeline_publishes_immutable_changed_records_only() {
    crate::test_thread::run(|| {
        let registry = crate::CreateLayoutRegistry();
        let mut host = crate::CreatePageHostEnvironment(64, 32);
        host.environment.device_pixel_ratio = 2.0;
        host.environment.layout_zoom_factor = 2.0;
        let mut decoder = crate::CreateSVGImageDecoderWithEnvironment(&registry, &host);
        let container = ContainerKey::new(64, 32, 1.0, 2.0);
        let mut created = decoder
            .create(17, Arc::from(ANIMATED_SVG), "image/svg+xml", &container)
            .unwrap();
        assert_eq!(created.initial_frame.resource_id, 17);
        assert_eq!(created.initial_frame.revision, 1);
        assert!(created.image.has_active_animation());

        let unchanged = created
            .image
            .apply_mutation(DocumentImageMutation::AdvanceTimeline {
                frame_time: Duration::ZERO,
                begin_frame_sequence: 1,
            })
            .unwrap();
        assert!(!unchanged
            .iter()
            .any(|effect| matches!(effect, DocumentImageEffect::FrameChanged { .. })));

        let changed = created
            .image
            .apply_mutation(DocumentImageMutation::AdvanceTimeline {
                frame_time: Duration::from_millis(500),
                begin_frame_sequence: 2,
            })
            .unwrap();
        let next = changed
            .iter()
            .find_map(|effect| match effect {
                DocumentImageEffect::FrameChanged { frame, .. } => Some(frame.clone()),
                _ => None,
            })
            .expect("observable animation change publishes one frame");
        assert_eq!(next.revision, 2);
        assert!(!Arc::ptr_eq(&created.initial_frame.record, &next.record));
        let old = paint::artifact::downcast_document_paint_record::<
            paint::artifact::DocumentPaintArtifactRecord,
        >(&created.initial_frame.record)
        .unwrap();
        let old_artifact = paint::artifact::DocumentRecordArtifact(old).unwrap();
        let resources = old_artifact.resources.as_ref().unwrap();
        assert_eq!(resources.device_pixel_ratio, 2.0);
        assert_eq!(resources.layout_zoom_factor, 1.0);
        let new = paint::artifact::downcast_document_paint_record::<
            paint::artifact::DocumentPaintArtifactRecord,
        >(&next.record)
        .unwrap();
        assert!(!std::ptr::eq(
            old_artifact,
            paint::artifact::DocumentRecordArtifact(new).unwrap()
        ));
        assert_eq!(
            created.initial_frame.revision, 1,
            "old snapshot stays immutable"
        );
    });
}

#[test]
fn document_image_container_is_part_of_the_published_snapshot() {
    crate::test_thread::run(|| {
        let registry = crate::CreateLayoutRegistry();
        let mut decoder = crate::CreateSVGImageDecoder(&registry);
        let original = ContainerKey::new(64, 32, 1.0, 1.0);
        let mut created = decoder
            .create(23, Arc::from(ANIMATED_SVG), "image/svg+xml", &original)
            .unwrap();
        let resized = ContainerKey::new(128, 64, 1.0, 2.0);
        let effects = created
            .image
            .apply_mutation(DocumentImageMutation::SetContainer {
                container: resized.clone(),
            })
            .unwrap();
        let frame = effects
            .iter()
            .find_map(|effect| match effect {
                DocumentImageEffect::FrameChanged { frame, .. } => Some(frame),
                _ => None,
            })
            .unwrap();
        assert_eq!(frame.container_key, resized);
        assert_ne!(frame.container_key, created.initial_frame.container_key);
    });
}
