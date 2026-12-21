//! The paint timing owners of a frame Document (Chromium 6c1d401f
//! core/paint/timing: PaintTiming, the text half of PaintTimingDetector /
//! LargestContentfulPaintCalculator and TextElementTiming) over the facts
//! Paint records into the committed artifact, and their presentation-time
//! reports to the Document's Window (WindowPerformance::
//! AddFirstPaintTiming / AddFirstContentfulPaintTiming /
//! OnLargestContentfulPaintUpdated / AddElementTiming).
//!
//! Paint records its timing facts as values (PaintController::
//! SetFirstPainted / SetTextPainted / SetImagePainted, HTMLCanvasPainter /
//! SVG MarkFirstContentfulPaint, TextPaintTimingDetector's aggregated text
//! observations with their visual rect mapped to the local root); the
//! Page reads them from the artifact the rendering update committed, as
//! LocalFrameView::RunPaintLifecyclePhase hands PaintController's flags
//! to PaintTiming::NotifyPaint (local_frame_view.cc), and registers one
//! presentation-time callback on the local root's widget
//! (PaintTiming::RegisterNotifyPresentationTime, paint_timing.cc:562-579).
//! The callback resolves with the frame's presentation feedback
//! (PaintTiming::ReportPresentationTime, paint_timing.cc:581-605) and the
//! Window's timeline creates the entries.
//!
//! Not translated here: image LCP and image element timing (Paint records
//! no ImagePaintTimingDetector observation yet), LCP's stop on scroll
//! (PaintTimingDetector::NotifyScroll; input stops it through the frame's
//! LayoutShiftTracker input state), the first-eligible-to-paint gate and
//! child frames' Documents (only the local root's artifact is read).
use super::*;
use webapi::realm_global::{PerformanceTimelineReport, ReportedPaintTiming, ReportedRect};

/// The paint timing state of one Document (PaintTiming is a Document
/// supplement; the detectors are its LocalFrameView's): a navigation's new
/// Document starts over.
#[derive(Default)]
pub(crate) struct DocumentPaintTiming {
    /// PaintTiming's first_paint_ / first_contentful_paint_ were marked.
    first_paint: Cell<bool>,
    first_contentful_paint: Cell<bool>,
    /// TextPaintTimingDetector's recorded aggregators (`recorded_set_`):
    /// each LayoutObject is recorded once.
    recorded_text: RefCell<HashSet<u64>>,
    /// LargestContentfulPaintCalculator's largest text candidate size and
    /// the largest size reported to the Window.
    largest_text_candidate_size: Cell<u64>,
    largest_reported_size: Rc<Cell<u64>>,
    /// TextElementTiming's reported elements (`element_timings_`).
    element_timing_reported: RefCell<HashSet<u64>>,
}

/// One entry waiting for its frame's presentation time.
enum PendingPaintTimingReport {
    Paint {
        first_contentful: bool,
    },
    LargestContentfulPaint {
        size: u64,
        id: String,
        element: Option<u64>,
    },
    TextElementTiming {
        rect: ReportedRect,
        identifier: String,
        id: String,
        element: Option<u64>,
    },
}

impl Page {
    /// PaintTiming::NotifyPaint, the text paint timing detectors and their
    /// presentation-time registration for the main frame's committed
    /// `artifact`, at the end of its rendering update.
    pub(super) fn NotifyPaintTiming(&self, main: &FrameDocument, artifact: &PaintArtifact) {
        let Some(window) = main.Window() else {
            return;
        };
        let timing = &main.paint_timing;
        let mut pending = Vec::new();
        // PaintTiming::NotifyPaint (paint_timing.cc:215-232): a first paint
        // marks first paint; contentful content (text, image, canvas, SVG:
        // MarkFirstContentfulPaint) marks first contentful paint, which
        // implies first paint (SetFirstContentfulPaint, paint_timing.cc:
        // 525-547). First paint is reported first.
        let contentful =
            artifact.first_contentful_painted || artifact.text_painted || artifact.image_painted;
        if (artifact.first_painted || contentful) && !timing.first_paint.replace(true) {
            pending.push(PendingPaintTimingReport::Paint {
                first_contentful: false,
            });
        }
        if contentful && !timing.first_contentful_paint.replace(true) {
            pending.push(PendingPaintTimingReport::Paint {
                first_contentful: true,
            });
        }
        self.CollectTextPaintTiming(main, artifact, &mut pending);
        if pending.is_empty() {
            return;
        }
        // PaintTimingInfo::paint_time: the end of this rendering update.
        let clock = self.state.CompositorClock();
        let paint_time = clock.InputTime(std::time::Instant::now());
        let window = Rc::downgrade(&window);
        let largest_reported_size = timing.largest_reported_size.clone();
        self.state.event_timing_widget.RegisterPresentationCallback(Box::new(
            move |details: interaction::embedder::timing::PresentationTimingDetails| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                let info = ReportedPaintTiming {
                    paint_time,
                    presentation_time: details.timestamp,
                };
                for report in pending {
                    let report = match report {
                        PendingPaintTimingReport::Paint { first_contentful } => {
                            PerformanceTimelineReport::PaintTiming {
                                first_contentful,
                                timing: info,
                            }
                        }
                        // LargestContentfulPaintCalculator::
                        // UpdateWebExposedLargestContentfulText
                        // (largest_contentful_paint_calculator.cc:231-267):
                        // only a candidate larger than the last reported one.
                        PendingPaintTimingReport::LargestContentfulPaint { size, id, element } => {
                            if size <= largest_reported_size.get() {
                                continue;
                            }
                            largest_reported_size.set(size);
                            PerformanceTimelineReport::LargestContentfulPaint {
                                timing: info,
                                size,
                                load_time: interaction::events::TimeTicks::new(),
                                id,
                                url: String::new(),
                                element,
                            }
                        }
                        // TextElementTiming::OnTextObjectPainted
                        // (text_element_timing.cc): "text-paint", no load
                        // time or intrinsic size.
                        PendingPaintTimingReport::TextElementTiming {
                            rect,
                            identifier,
                            id,
                            element,
                        } => PerformanceTimelineReport::ElementTiming {
                            name: "text-paint",
                            url: String::new(),
                            rect,
                            timing: info,
                            load_time: interaction::events::TimeTicks::new(),
                            identifier,
                            natural_width: 0,
                            natural_height: 0,
                            id,
                            element,
                        },
                    };
                    window.web_api.ReportPerformanceTimelineEntry(report);
                }
            },
        ));
    }

    /// TextPaintTimingDetector::RecordAggregatedText
    /// (text_paint_timing_detector.cc) for each aggregated text Paint
    /// observed this update: the LCP text candidate
    /// (LargestContentfulPaintCalculator::ProcessLcpCandidates, the
    /// candidate's size is its visual rect area clipped to the viewport) and
    /// TextElementTiming for an aggregator with an `elementtiming`
    /// attribute.
    fn CollectTextPaintTiming(
        &self,
        main: &FrameDocument,
        artifact: &PaintArtifact,
        pending: &mut Vec<PendingPaintTimingReport>,
    ) {
        if artifact.text_paint_observations.is_empty() {
            return;
        }
        let timing = &main.paint_timing;
        // PaintTimingDetector::NotifyInputEvent stops LCP recording at the
        // first excluding input (the frame's LayoutShiftTracker records the
        // same events).
        let lcp_stopped = main.Interaction().is_some_and(|interaction| {
            interaction
                .Query()
                .LayoutShiftInput()
                .is_some_and(|input| input.observed_input_or_scroll)
        });
        let viewport = main.view.size.get();
        let (viewport_width, viewport_height) =
            (viewport.width() as f64, viewport.height() as f64);
        let owner = main.document.borrow();
        let document = owner.GetDocument();
        let mut largest: Option<(u64, u64)> = None;
        for observation in &artifact.text_paint_observations {
            // IgnorePaintTimingScope::ShouldIgnore: inside an opacity: 0
            // subtree, unless only the document element is invisible.
            if observation.ignore_depth > 1
                || (observation.ignore_depth == 1 && !observation.document_element_is_invisible)
            {
                continue;
            }
            // Fully transparent text without shadow or stroke paints nothing
            // a user sees (text_fragment_painter.cc paint timing).
            if observation.color_is_fully_transparent
                && !observation.has_text_shadow
                && !observation.has_text_stroke
            {
                continue;
            }
            if !timing.recorded_text.borrow_mut().insert(observation.layout_object_identity) {
                continue;
            }
            // The visual rect in the local root, clipped to the viewport
            // (PaintTimingDetector::CalculateVisualRect).
            let rect = &observation.local_root_visual_rect;
            let left = rect.x.max(0.0);
            let top = rect.y.max(0.0);
            let right = (rect.x + rect.width).min(viewport_width);
            let bottom = (rect.y + rect.height).min(viewport_height);
            if right <= left || bottom <= top {
                continue;
            }
            let Some(index) = document.FindNodeById(observation.node_id) else {
                continue;
            };
            // The element is exposed while connected and outside a shadow
            // tree (LargestContentfulPaint::element,
            // PerformanceElementTiming::element).
            let exposed = (document.IsConnectedToDocument(index) && !document.IsInShadowTree(index))
                .then_some(observation.node_id);
            let attribute = |name: &str| {
                document
                    .Node(index)
                    .AttributeValueUTF16(name)
                    .map(|value| String::from_utf16_lossy(&value))
                    .unwrap_or_default()
            };
            // TextElementTiming::NeededForElementTiming.
            if document.TextPaintNeedsElementTiming(index).unwrap_or(false)
                && timing.element_timing_reported.borrow_mut().insert(observation.node_id)
            {
                pending.push(PendingPaintTimingReport::TextElementTiming {
                    rect: ReportedRect {
                        x: left,
                        y: top,
                        width: right - left,
                        height: bottom - top,
                    },
                    identifier: attribute("elementtiming"),
                    id: attribute("id"),
                    element: exposed,
                });
            }
            if lcp_stopped {
                continue;
            }
            let size = ((right - left) * (bottom - top)) as u64;
            if size > timing.largest_text_candidate_size.get()
                && largest.is_none_or(|(largest_size, _)| size > largest_size)
            {
                largest = Some((size, observation.node_id));
            }
        }
        if let Some((size, node_id)) = largest {
            timing.largest_text_candidate_size.set(size);
            let index = document.FindNodeById(node_id);
            let element = index
                .filter(|index| {
                    document.IsConnectedToDocument(*index) && !document.IsInShadowTree(*index)
                })
                .map(|_| node_id);
            let id = index
                .and_then(|index| document.Node(index).AttributeValueUTF16("id"))
                .map(|value| String::from_utf16_lossy(&value))
                .unwrap_or_default();
            pending.push(PendingPaintTimingReport::LargestContentfulPaint { size, id, element });
        }
    }
}
