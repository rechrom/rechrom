//! Replace one slot while its parent and siblings keep their defaults.
use super::super::{id, layout_engines, Page, PageConfig, PageRendering, SnapshotCompositor};
use super::{assemble, Calls, Probe, PROBE_EXPANSION_RATIO};
use paint::registry::pre_paint::*;
use paint::registry::{IPaintLayerPainter, PaintContext, PaintFlags, PaintLayerPainter};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Properties,
    Invalidator,
    Culling,
    Object,
    Boxes,
    Cells,
    Walk,
}

impl Slot {
    fn select(self, calls: &Rc<Calls>) -> Box<dyn IPrePaintEngine> {
        if self == Self::Walk {
            let walk: Box<dyn IPrePaintEngine> = Box::new(PrePaintEngine::default());
            return Box::new(Probe(calls.clone(), walk));
        }
        let selected = |slot| (slot == self).then_some(calls);
        Box::new(assemble([
            selected(Self::Properties),
            selected(Self::Invalidator),
            selected(Self::Culling),
            selected(Self::Object),
            selected(Self::Boxes),
            selected(Self::Cells),
        ]))
    }
}

// Observe the result at recording time, before Paint validates the clients.
struct ObserveLayer(Slot, Rc<Cell<bool>>);
impl IPaintLayerPainter for ObserveLayer {
    fn Paint(
        &self,
        root: PaintFragmentCursor<'_>,
        context: &RefCell<PaintContext<'_>>,
        frames: &dyn LocalFrameRoots,
        flags: PaintFlags,
    ) -> PaintResult {
        let reason = root
            .PaintData()
            .paint
            .DisplayItemClientState()
            .invalidation_reason;
        match self.0 {
            Slot::Properties => assert!(
                root.PrePaintData::<PrePaintFragmentData>()
                    .unwrap()
                    .RechromPaint()
                    .fixed_background_acts_as_scroll
            ),
            Slot::Object => assert_eq!(reason, Some(PaintInvalidationReason::kPaintProperty)),
            Slot::Boxes => assert_eq!(reason, Some(PaintInvalidationReason::kFullLayer)),
            _ => {}
        }
        self.1.set(true);
        PaintLayerPainter.Paint(root, context, frames, flags)
    }
}

pub(in crate::page::layout_output_tests) fn verify_independent_replacements(
    context: &crate::BrowserContext,
) {
    use Slot::*;
    for slot in [Walk, Properties, Invalidator, Culling, Object, Boxes, Cells] {
        let calls = Rc::new(Calls {
            isolated: true,
            ..Default::default()
        });
        let recorded = Rc::new(Cell::new(false));
        let paint = paint::PaintEngine::new(
            Default::default(),
            slot.select(&calls),
            Box::new(ObserveLayer(slot, recorded.clone())),
            paint::registry::Full(),
        );
        let rendering = PageRendering {
            paint: Some(Rc::new(RefCell::new(paint))),
            compositor: Some(Box::new(SnapshotCompositor)),
            ..layout_engines()
        };
        let mut page = Page::new(PageConfig::new(context, 96., 64., rendering)).unwrap();
        for color in ["red", "blue"] {
            page.ParseDocumentSource(&format!(
                "<!doctype html><body style='margin:0;background:{color}'>\
                 <div id=scroller style='overflow:auto;height:24px'>\
                 <table><tr><td style='height:120px;width:20px'></td></tr></table></div>"
            ))
            .unwrap();
            assert!(recorded.take(), "{slot:?} never reached paint");
            assert!(calls.updates.take() > 0, "{slot:?} skipped");
            assert_eq!(Rc::strong_count(&calls), 2, "{slot:?} must have one owner");
            let resets = calls.resets.take();
            if color == "blue" {
                assert!(resets > 0, "{slot:?} missed document reset");
            }
            match slot {
                Walk => assert_eq!(
                    page.CurrentPaintArtifact()
                        .unwrap()
                        .property_tree_update_cause
                        .path,
                    "selected_prepaint"
                ),
                Culling => calls.assert_culling(PROBE_EXPANSION_RATIO),
                Invalidator => assert_eq!(calls.propagation.take(), [true]),
                Cells => assert_eq!(calls.propagation.take(), [true, true, false]),
                _ => {}
            }
        }
        if slot == Walk {
            verify_scroll_retry(&mut page, &calls);
        }
        drop(page);
        assert_eq!(Rc::strong_count(&calls), 1, "{slot:?} survived Page");
    }
}

fn verify_scroll_retry(page: &mut Page, calls: &Calls) {
    use layout_style::style::scroll_enums::mojom::blink::ScrollType;
    let target_node_id = id(&page.state, "scroller");
    for sequence_number in 1..=3 {
        let offset = Offset {
            x: 0.,
            y: 8. * sequence_number as f64,
        };
        let before_walks = calls.updates.get();
        let (recording, generation) = {
            let current = page.CurrentPaintArtifact().unwrap();
            (
                current.recording_revision,
                current.property_tree_update_generation,
            )
        };
        if sequence_number == 3 {
            // A compositor acknowledgement moves the area before Document
            // queues it. Paint should update the same nodes without a walk.
            let doc = page.MainDocument();
            let before = doc
                .Layout()
                .borrow_mut()
                .ScrollMut()
                .SetScrollOffset(target_node_id, offset, ScrollType::kCompositor)
                .unwrap();
            let invalidation = doc
                .engines
                .document
                .DidCompositorScroll(target_node_id, before, offset);
            page.state.MainFrame().ApplyInvalidation(invalidation);
            let _ = page
                .state
                .PaintEngine()
                .borrow_mut()
                .Apply(paint::PaintMutation::SetPaintArtifactCompositorNeedsUpdate);
        } else {
            page.state
                .MainFrame()
                .SetScrollOffset(document::ScrollMutation {
                    target_node_id,
                    offset,
                    scroll_type: ScrollType::kProgrammatic,
                });
        }
        let frame_time = std::time::Instant::now();
        let interval = std::time::Duration::from_millis(16);
        page.UpdateRendering(foundation::begin_frame::BeginFrameArgs {
            source_id: 1,
            sequence_number,
            frame_time,
            deadline: frame_time + interval,
            interval,
        })
        .unwrap();
        assert_eq!(calls.scroll_attempts.get(), sequence_number as usize);
        if sequence_number == 1 {
            assert!(
                calls.updates.take() > 0,
                "rejected batch did not fall back to Walk"
            );
        } else {
            assert!(
                calls.applied_scroll.take(),
                "scroll batch {sequence_number} was not applied"
            );
        }
        if sequence_number == 3 {
            let current = page.CurrentPaintArtifact().unwrap();
            assert_eq!(calls.updates.get(), before_walks);
            assert_eq!(current.recording_revision, recording);
            assert_ne!(current.property_tree_update_generation, generation);
        }
    }
}
