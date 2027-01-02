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
                TURBULENCE_FILTER_SVG,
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
    use std::{cell::RefCell, rc::Rc};

    #[derive(Default)]
    struct ImageSheets {
        seen: RefCell<Vec<dom::Node>>,
        detached: RefCell<Vec<dom::Node>>,
    }

    impl crate::IActiveStyleSheetsEngine for ImageSheets {
        fn CollectActiveStyleSheets(
            &self,
            context: &mut crate::ActiveStyleSheetsContext<'_>,
        ) -> Result<(), crate::StyleSheetError> {
            // Only the SVG's own <style> belongs in the author list.
            let mut candidates = context.Candidates();
            assert_eq!(candidates.len(), 1);
            assert_ne!(candidates.next().unwrap().Sheet().owner_node_id, 0);
            let root = context.GetDocument().NodeHandle(context.GetDocument().Root());
            let mut seen = self.seen.borrow_mut();
            if !seen.contains(&root) {
                seen.push(root);
            }
            if seen.len() == 1 {
                return Err(crate::StyleSheetError::Unsupported("reject first SVG"));
            }
            crate::ActiveStyleSheetsEngine.CollectActiveStyleSheets(context)
        }

        fn DidDetach(&self, document: dom::Node) {
            self.detached.borrow_mut().push(document);
        }
    }

    crate::test_thread::run(|| {
        let registry = crate::CreateLayoutRegistry();
        let mut host = crate::CreatePageHostEnvironment(64, 32);
        host.environment.device_pixel_ratio = 2.0;
        host.environment.layout_zoom_factor = 2.0;
        let sheets = Rc::new(ImageSheets::default());
        let components = crate::StyleComponents {
            style_sheets: Rc::new(crate::StyleSheetEngine::new(
                Some(Rc::new(crate::UserAgentStyleSheetEngine::default())),
                Some(Rc::new(crate::StyleSheetSourceEngine)),
                sheets.clone(),
                Rc::new(crate::RuleSetSynchronizationEngine),
            )),
            ..Default::default()
        };
        let mut decoder = crate::CreateSVGImageDecoderWithStyle(&registry, &host, components);
        let container = ContainerKey::new(64, 32, 1.0, 2.0);
        let error = decoder.create(17, ANIMATED_SVG, "image/svg+xml", &container)
            .err().expect("the first style update must reject the image");
        assert!(error.to_string().contains("reject first SVG"));
        assert_eq!(sheets.detached.borrow().as_slice(), &[sheets.seen.borrow()[0]]);
        let mut created = decoder
            .create(17, ANIMATED_SVG, "image/svg+xml", &container)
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
        assert_eq!(sheets.seen.borrow().len(), 2);
        assert_eq!(sheets.detached.borrow().len(), 1);
        drop(created.image);
        assert_eq!(*sheets.detached.borrow(), *sheets.seen.borrow());
        assert_eq!(next.revision, 2, "published frames can outlive the isolated document");
    });
}

// Rewalking the original stylesheet used to resurrect an animation whose
// rule the selected matcher rejected during style resolution.
#[test]
fn document_image_timeline_respects_the_selected_matcher() {
    use std::{cell::Cell, rc::Rc};

    struct RejectRect(Cell<bool>, crate::StyleRuleMatchingEngine);
    impl crate::IStyleRuleMatchingEngine for RejectRect {
        fn Match(&self, context: crate::RuleMatchingContext<'_, '_>) -> bool {
            if !context.IsUserAgent() && context.Selector().SelectorText().Utf8() == "rect" {
                self.0.set(true);
                return false;
            }
            crate::IStyleRuleMatchingEngine::Match(&self.1, context)
        }
    }

    crate::test_thread::run(|| {
        let matching = Rc::new(RejectRect(Cell::new(false), Default::default()));
        let mut decoder = crate::CreateSVGImageDecoderWithStyle(
            &crate::CreateLayoutRegistry(),
            &crate::CreatePageHostEnvironment(64, 32),
            crate::StyleComponents {
                matching: matching.clone(),
                ..Default::default()
            },
        );
        let container = ContainerKey::new(64, 32, 1.0, 1.0);
        let mut created = decoder
            .create(12, ANIMATED_SVG, "image/svg+xml", &container)
            .unwrap();
        assert!(matching.0.get());
        assert!(!created.image.has_active_animation());
        assert!(created.effects.is_empty());
        for (sequence, ms) in [(1, 0), (2, 500)] {
            let effects = created.image.apply_mutation(DocumentImageMutation::AdvanceTimeline {
                frame_time: Duration::from_millis(ms),
                begin_frame_sequence: sequence,
            }).unwrap();
            assert!(effects.is_empty());
        }
    });
}

// A decoder-side parse used to mark these owners as processed before
// Style could check the type or retain the media condition.
#[test]
fn document_image_style_element_type_and_media_control_animation() {
    crate::test_thread::run(|| {
        let mut decoder = crate::CreateSVGImageDecoder(&crate::CreateLayoutRegistry());
        let container = ContainerKey::new(64, 32, 1.0, 1.0);
        for (id, attributes, active) in [
            (40, "type='text/plain'", false),
            (41, "media='print'", false),
            (42, "type='text/css' media='screen'", true),
        ] {
            let svg = std::str::from_utf8(ANIMATED_SVG)
                .unwrap()
                .replace("<style>", &format!("<style {attributes}>"));
            let created = decoder
                .create(id, svg.as_bytes(), "image/svg+xml", &container)
                .unwrap();
            assert_eq!(created.image.has_active_animation(), active, "{attributes}");
            assert_eq!(
                created.effects.iter().any(|effect| matches!(effect, DocumentImageEffect::RequestBeginFrame)),
                active,
                "{attributes}"
            );
        }
    });
}

#[test]
fn document_image_container_is_part_of_the_published_snapshot() {
    crate::test_thread::run(|| {
        let registry = crate::CreateLayoutRegistry();
        let mut decoder = crate::CreateSVGImageDecoder(&registry);
        let original = ContainerKey::new(64, 32, 1.0, 1.0);
        // One image, two consumers. Only the narrower use animates.
        let svg = std::str::from_utf8(ANIMATED_SVG).unwrap().replace(
            "rect { animation: move 1s linear infinite; fill: rgb(255, 0, 0); }",
            "@media (max-width:100px) { rect { animation: move 1s linear infinite; } }",
        );
        let mut created = decoder
            .create(23, svg.as_bytes(), "image/svg+xml", &original)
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
        assert_eq!(frame.animation_info.animation_type, image_resource::PaintImageAnimationType::Static);
        assert!(created.image.has_active_animation());
        for (sequence, millis, changed) in [(1, 0, false), (2, 500, true), (3, 500, false)] {
            let effects = created.image.apply_mutation(DocumentImageMutation::AdvanceTimeline {
                frame_time: Duration::from_millis(millis),
                begin_frame_sequence: sequence,
            }).unwrap();
            let frames = effects.iter().filter_map(|effect| match effect {
                DocumentImageEffect::FrameChanged { frame, .. } => Some(&frame.container_key),
                _ => None,
            }).collect::<Vec<_>>();
            assert_eq!(frames, if changed { vec![&original] } else { Vec::new() });
            assert!(effects.iter().any(|e| matches!(e, DocumentImageEffect::RequestBeginFrame)));
        }
    });
}

// The last installed media query used to decide whether every consumer
// repainted. Each width should publish just as it does when used alone.
#[test]
fn document_image_publishes_each_animation_at_its_own_cadence() {
    crate::test_thread::run(|| {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
            <style>
              @keyframes move { from { transform: translateX(0px) } to { transform: translateX(20px) } }
              @keyframes fade { from { opacity: 1 } to { opacity: 0 } }
              @media (max-width: 100px) { rect { animation: move 1s linear infinite } }
              @media (min-width: 101px) { rect { animation: fade 2s 0.75s linear infinite } }
            </style><rect width="16" height="16"/>
        </svg>"#;
        let mut decoder = crate::CreateSVGImageDecoder(&crate::CreateLayoutRegistry());
        let key = |width| ContainerKey::new(width, 32, 1.0, 1.0);
        for (id, first, second) in [(46, 64, 128), (47, 128, 64)] {
            let mut created = decoder.create(id, svg, "image/svg+xml", &key(first)).unwrap();
            created.image.apply_mutation(DocumentImageMutation::SetContainer {
                container: key(second),
            }).unwrap();
            for (sequence, ms, expected) in [
                (1, 0, &[][..]),
                (2, 100, &[64]),
                (3, 500, &[64]),
                (4, 500, &[]),
                (5, 1000, &[first, second]),
                (6, 1500, &[first, second]),
                // The transform repeats after 1s. Only opacity changed.
                (7, 2500, &[128]),
            ] {
                let effects = created.image.apply_mutation(DocumentImageMutation::AdvanceTimeline {
                    frame_time: Duration::from_millis(ms),
                    begin_frame_sequence: sequence,
                }).unwrap();
                let changed = effects.iter().filter_map(|effect| match effect {
                    DocumentImageEffect::FrameChanged { frame, cause } => {
                        assert_eq!(cause.begin_frame_sequence, sequence);
                        Some(frame.container_key.width)
                    }
                    _ => None,
                }).collect::<Vec<_>>();
                assert_eq!(changed, expected, "first width {first}, time {ms}ms");
                assert!(effects.iter().any(|e| matches!(e, DocumentImageEffect::RequestBeginFrame)));
            }
        }
    });
}
