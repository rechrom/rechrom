//! The paint timing owners of a frame Document (Chromium 6c1d401f
//! core/paint/timing: PaintTiming, PaintTimingDetector with its text and
//! image detectors, LargestContentfulPaintCalculator, TextElementTiming and
//! ImageElementTiming) over the facts Paint records into the committed
//! artifact, their presentation-time reports to the Document's Window
//! (WindowPerformance::AddFirstPaintTiming / AddFirstContentfulPaintTiming /
//! OnLargestContentfulPaintUpdated / AddElementTiming), and the layout
//! shift PrePaint reports (LayoutShiftTracker::ReportShift /
//! SubmitPerformanceEntry).
//!
//! Paint records its timing facts as values (PaintController::
//! SetFirstPainted / SetTextPainted / SetImagePainted, HTMLCanvasPainter /
//! SVG MarkFirstContentfulPaint, TextPaintTimingDetector's aggregated text
//! and ImagePainter's image paints with their visual rect mapped to the
//! local root); the Page reads them from the artifact the rendering update
//! committed, as LocalFrameView::RunPaintLifecyclePhase hands
//! PaintController's flags to PaintTiming::NotifyPaint (local_frame_view.cc),
//! and registers one presentation-time callback on the local root's widget
//! (PaintTiming::RegisterNotifyPresentationTime, paint_timing.cc:562-579).
//! The callback resolves with the frame's presentation feedback
//! (PaintTiming::ReportPresentationTime, paint_timing.cc:581-605) and the
//! Window's timeline creates the entries.
//!
//! Not translated here: background-image LCP and element timing (Paint
//! records only ImagePainter's image paints), an image's `currentSrc` from
//! `srcset` (the `src` attribute names the image) and ImageResourceContent's
//! load end (the Window's timeline reads the image's resource timing
//! entry), the first-eligible-to-paint gate and child frames' Documents
//! (only the local root's artifact is read).
use super::*;
use webapi::realm_global::{
    PerformanceTimelineReport, ReportedLayoutShiftSource, ReportedPaintTiming, ReportedRect,
};

/// The paint timing state of one Document (PaintTiming is a Document
/// supplement; the detectors are its LocalFrameView's): a navigation's new
/// Document starts over.
#[derive(Default)]
pub(crate) struct DocumentPaintTiming {
    /// PaintTiming's first_paint_ / first_contentful_paint_ were marked.
    first_paint: Cell<bool>,
    first_contentful_paint: Cell<bool>,
    /// TextPaintTimingDetector's and ImagePaintTimingDetector's recorded
    /// LayoutObjects (`recorded_set_`, ImageRecordsManager): each is
    /// recorded once.
    recorded_text: RefCell<HashSet<u64>>,
    recorded_images: RefCell<HashSet<u64>>,
    /// LargestContentfulPaintCalculator's largest candidate size and the
    /// largest size reported to the Window.
    largest_candidate_size: Cell<u64>,
    largest_reported_size: Rc<Cell<u64>>,
    /// PaintTimingDetector::NotifyScroll stopped LCP recording.
    stopped_by_scroll: Cell<bool>,
    /// TextElementTiming's and ImageElementTiming's reported elements.
    element_timing_reported: RefCell<HashSet<u64>>,
    /// LayoutShiftTracker's `pointerdown_pending_data_` score deltas
    /// (score_delta, weighted_score_delta), buffered while a pointer is down
    /// (layout_shift_tracker.cc:572-578).
    layout_shift_pointerdown_pending: Cell<(f64, f64)>,
    /// LayoutShiftTracker's `score_` and `weighted_score_`: the cumulative
    /// scores of the shifts without recent input.
    layout_shift_score: Cell<f64>,
    layout_shift_weighted_score: Cell<f64>,
}

impl DocumentPaintTiming {
    pub(super) fn HasFirstContentfulPaint(&self) -> bool {
        self.first_contentful_paint.get()
    }

    /// PaintTimingDetector::NotifyScroll (paint_timing_detector.cc): a user
    /// or compositor scroll stops the largest contentful paint candidates.
    pub(super) fn NotifyScroll(&self, scroll_type: layout_style::style::scroll_enums::mojom::blink::ScrollType) {
        use layout_style::style::scroll_enums::mojom::blink::ScrollType;
        if scroll_type == ScrollType::kUser || scroll_type == ScrollType::kCompositor {
            self.stopped_by_scroll.set(true);
        }
    }
}

/// One entry waiting for its frame's presentation time.
enum PendingPaintTimingReport {
    Paint {
        first_contentful: bool,
    },
    LargestContentfulPaint {
        size: u64,
        id: String,
        url: String,
        element: Option<u64>,
    },
    ElementTiming {
        name: &'static str,
        url: String,
        rect: ReportedRect,
        identifier: String,
        natural_size: (u32, u32),
        id: String,
        element: Option<u64>,
    },
}

/// One LCP candidate of this update.
struct Candidate {
    size: u64,
    node_id: u64,
    url: String,
}

impl super::lifecycle::PageLifecycle<'_> {
    /// PaintTiming::NotifyPaint, the paint timing detectors and their
    /// presentation-time registration for the main frame's committed
    /// `artifact`, at the end of its rendering update.
    pub(super) fn NotifyPaintTiming(&self, main: &DocumentEngines, artifact: &PaintArtifact) {
        let Some(window) = main.Window() else {
            return;
        };
        let timing = &main.paint_timing;
        // PaintTiming::NotifyPaint (paint_timing.cc:215-232): a first paint
        // marks first paint; contentful content (text, image, canvas, SVG:
        // MarkFirstContentfulPaint) marks first contentful paint, which
        // implies first paint (SetFirstContentfulPaint, paint_timing.cc:
        // 525-547). First paint is reported first.
        let contentful =
            artifact.first_contentful_painted || artifact.text_painted || artifact.image_painted;
        // Loading also reads first contentful paint without a JS timeline.
        let first = (artifact.first_painted || contentful) && !timing.first_paint.replace(true);
        let first_contentful = contentful && !timing.first_contentful_paint.replace(true);
        if !window.web_api.HasPerformanceTimeline() {
            return;
        }
        let mut pending = Vec::new();
        if first {
            pending.push(PendingPaintTimingReport::Paint {
                first_contentful: false,
            });
        }
        if first_contentful {
            pending.push(PendingPaintTimingReport::Paint {
                first_contentful: true,
            });
        }
        self.CollectContentPaintTiming(main, artifact, &mut pending);
        if pending.is_empty() {
            return;
        }
        // PaintTimingInfo::paint_time: the end of this rendering update.
        let clock = self.state.CompositorClock();
        let paint_time = clock.InputTime(std::time::Instant::now());
        let window = Rc::downgrade(&window);
        let largest_reported_size = timing.largest_reported_size.clone();
        // Keep the navigation's original clock and identity through presentation.
        let navigation = main.document.borrow().GetDocument().DocumentLoaderLoadTiming()
            .and_then(|timing| timing.navigation_start.get());
        let frame = self.state.MainFrame().state.Identity();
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
                            use browser_tracing::timeline as tl;
                            if browser_tracing::enabled() {
                                let ticks = CompositorTimeTicks::FromMicroseconds(details.timestamp.ToInternalValue());
                                if let (Some(start), Some(at)) = (navigation, clock.Instant(ticks)) {
                                    let name = if first_contentful { "firstContentfulPaint" } else { "firstPaint" };
                                    tl::instant_at("loading,rail,devtools.timeline", name, Some(at), &|| {
                                        tl::json!({"frame":frame.to_string(),"data":{
                                            "navigationId":tl::navigation_id(frame, start),
                                            "isMainFrame":true,"isOutermostMainFrame":true}})
                                    });
                                }
                            }
                            PerformanceTimelineReport::PaintTiming {
                                first_contentful,
                                timing: info,
                            }
                        }
                        // LargestContentfulPaintCalculator::
                        // UpdateWebExposedLargestContentfulPaintIfNeeded
                        // (largest_contentful_paint_calculator.cc:154-267):
                        // only a candidate larger than the last reported one.
                        PendingPaintTimingReport::LargestContentfulPaint {
                            size,
                            id,
                            url,
                            element,
                        } => {
                            if size <= largest_reported_size.get() {
                                continue;
                            }
                            largest_reported_size.set(size);
                            use browser_tracing::timeline as tl;
                            if browser_tracing::enabled() {
                                let ticks = CompositorTimeTicks::FromMicroseconds(details.timestamp.ToInternalValue());
                                if let (Some(start), Some(at)) = (navigation, clock.Instant(ticks)) {
                                    tl::instant_at("loading,rail,devtools.timeline", "largestContentfulPaint::Candidate", Some(at), &|| {
                                        tl::json!({"frame":frame.to_string(),"data":{
                                            "navigationId":tl::navigation_id(frame, start),
                                            "isMainFrame":true,"isOutermostMainFrame":true,
                                            "type":if url.is_empty() {"text"} else {"image"},
                                            "size":size,"nodeId":element,"imageUrl":url}})
                                    });
                                }
                            }
                            PerformanceTimelineReport::LargestContentfulPaint {
                                timing: info,
                                size,
                                load_time: interaction::events::TimeTicks::new(),
                                id,
                                url,
                                element,
                            }
                        }
                        // TextElementTiming / ImageElementTiming
                        // (text_element_timing.cc, image_element_timing.cc).
                        PendingPaintTimingReport::ElementTiming {
                            name,
                            url,
                            rect,
                            identifier,
                            natural_size,
                            id,
                            element,
                        } => PerformanceTimelineReport::ElementTiming {
                            name,
                            url,
                            rect,
                            timing: info,
                            load_time: interaction::events::TimeTicks::new(),
                            identifier,
                            natural_width: natural_size.0,
                            natural_height: natural_size.1,
                            id,
                            element,
                        },
                    };
                    window.web_api.ReportPerformanceTimelineEntry(report);
                }
            },
        ));
    }

    /// TextPaintTimingDetector::RecordAggregatedText and
    /// ImagePaintTimingDetector::RecordImage for each text aggregation and
    /// image painted this update: the LCP candidates
    /// (LargestContentfulPaintCalculator::ProcessLcpCandidates; a
    /// candidate's size is its visual rect area clipped to the viewport, an
    /// image's downscaled to its intrinsic area, ImageRecordsManager) and the
    /// element timing of elements with an `elementtiming` attribute.
    fn CollectContentPaintTiming(
        &self,
        main: &DocumentEngines,
        artifact: &PaintArtifact,
        pending: &mut Vec<PendingPaintTimingReport>,
    ) {
        if artifact.text_paint_observations.is_empty() && artifact.image_paint_observations.is_empty()
        {
            return;
        }
        let timing = &main.paint_timing;
        // PaintTimingDetector::NotifyInputEvent / NotifyScroll stop LCP
        // recording at the first excluding input (the frame's
        // LayoutShiftTracker records the same events) or user scroll.
        let lcp_stopped = timing.stopped_by_scroll.get()
            || main.Interaction().is_some_and(|interaction| {
                interaction
                    .Query()
                    .LayoutShiftInput()
                    .is_some_and(|input| input.observed_input_or_scroll)
            });
        // LocalFrameView::Size of the local root: the widget-sized layout
        // size (`view.size` carries only a child frame's own size; it is
        // empty for the local root, which clipped every candidate away).
        let viewport = self.state.MainFrame().View().LayoutSize();
        let (viewport_width, viewport_height) = (viewport.width, viewport.height);
        // PaintTimingDetector::CalculateVisualRect's viewport clip.
        let clip = |rect: &paint::artifact::PaintRect| -> Option<ReportedRect> {
            let left = rect.x.max(0.0);
            let top = rect.y.max(0.0);
            let right = (rect.x + rect.width).min(viewport_width);
            let bottom = (rect.y + rect.height).min(viewport_height);
            (right > left && bottom > top).then_some(ReportedRect {
                x: left,
                y: top,
                width: right - left,
                height: bottom - top,
            })
        };
        let owner = main.document.borrow();
        let document = owner.GetDocument();
        let attribute = |index: usize, name: &str| {
            document
                .Node(index)
                .AttributeValueUTF16(name)
                .map(|value| String::from_utf16_lossy(&value))
                .unwrap_or_default()
        };
        // The element is exposed while connected and outside a shadow tree
        // (LargestContentfulPaint::element, PerformanceElementTiming::element).
        let exposed = |index: usize, node_id: u64| {
            (document.IsConnectedToDocument(index) && !document.IsInShadowTree(index))
                .then_some(node_id)
        };
        let mut largest: Option<Candidate> = None;
        let mut consider = |candidate: Candidate| {
            if lcp_stopped || candidate.size <= timing.largest_candidate_size.get() {
                return;
            }
            if largest.as_ref().is_none_or(|largest| candidate.size > largest.size) {
                largest = Some(candidate);
            }
        };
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
            let Some(rect) = clip(&observation.local_root_visual_rect) else {
                continue;
            };
            let Some(index) = document.FindNodeById(observation.node_id) else {
                continue;
            };
            // TextElementTiming::NeededForElementTiming.
            if document.TextPaintNeedsElementTiming(index).unwrap_or(false)
                && timing.element_timing_reported.borrow_mut().insert(observation.node_id)
            {
                pending.push(PendingPaintTimingReport::ElementTiming {
                    name: "text-paint",
                    url: String::new(),
                    rect,
                    identifier: attribute(index, "elementtiming"),
                    natural_size: (0, 0),
                    id: attribute(index, "id"),
                    element: exposed(index, observation.node_id),
                });
            }
            consider(Candidate {
                size: (rect.width * rect.height) as u64,
                node_id: observation.node_id,
                url: String::new(),
            });
        }
        for observation in &artifact.image_paint_observations {
            if observation.ignore_depth > 1
                || (observation.ignore_depth == 1 && !observation.document_element_is_invisible)
            {
                continue;
            }
            if !timing.recorded_images.borrow_mut().insert(observation.layout_object_identity) {
                continue;
            }
            let Some(rect) = clip(&observation.local_root_visual_rect) else {
                continue;
            };
            let Some(index) = document.FindNodeById(observation.node_id) else {
                continue;
            };
            // The image's absolute URL (ImageResourceContent::Url): the
            // element's `src` completed against the Document's base URL.
            let source = attribute(index, "src");
            let url = main
                .Resources()
                .and_then(|resources| resources.CompleteURL(&source))
                .map_or(source, |url| url.to_string());
            // ImageElementTiming::NotifyImagePainted: "image-paint" with the
            // image's intrinsic size.
            if document
                .Node(index)
                .AttributeValueUTF16("elementtiming")
                .is_some()
                && !document.IsInShadowTree(index)
                && timing.element_timing_reported.borrow_mut().insert(observation.node_id)
            {
                pending.push(PendingPaintTimingReport::ElementTiming {
                    name: "image-paint",
                    url: url.clone(),
                    rect,
                    identifier: attribute(index, "elementtiming"),
                    natural_size: (
                        observation.intrinsic_width as u32,
                        observation.intrinsic_height as u32,
                    ),
                    id: attribute(index, "id"),
                    element: exposed(index, observation.node_id),
                });
            }
            // ImagePaintTimingDetector's DownScaleIfIntrinsicSizeIsSmaller:
            // an upscaled image counts its intrinsic area.
            let mut size = rect.width * rect.height;
            let displayed = observation.local_root_visual_rect.width
                * observation.local_root_visual_rect.height;
            let intrinsic = observation.intrinsic_width * observation.intrinsic_height;
            if intrinsic > 0.0 && displayed > 0.0 && intrinsic < displayed {
                size *= intrinsic / displayed;
            }
            consider(Candidate {
                size: size as u64,
                node_id: observation.node_id,
                url,
            });
        }
        if let Some(candidate) = largest {
            timing.largest_candidate_size.set(candidate.size);
            let index = document.FindNodeById(candidate.node_id);
            let element = index.and_then(|index| exposed(index, candidate.node_id));
            let id = index.map(|index| attribute(index, "id")).unwrap_or_default();
            pending.push(PendingPaintTimingReport::LargestContentfulPaint {
                size: candidate.size,
                id,
                url: candidate.url,
                element,
            });
        }
    }
}

impl DocumentEngines {
    /// The end of LayoutShiftTracker::NotifyPrePaintFinishedInternal
    /// (layout_shift_tracker.cc:572-578) for one walk's shift of this
    /// frame: while a pointer or a mouse button is down the score deltas
    /// are buffered (pointerdown_pending_data_) until the input half
    /// releases them ([`Self::ReportBufferedLayoutShift`]); otherwise the
    /// shift is reported.
    pub(super) fn NotifyLayoutShift(
        &self,
        start_time: interaction::events::TimeTicks,
        score: f64,
        weighted_score: f64,
        sources: Vec<ReportedLayoutShiftSource>,
    ) {
        let buffering = self
            .Interaction()
            .and_then(|interaction| interaction.Query().LayoutShiftInput())
            .is_some_and(|input| input.is_buffering_pointerdown);
        if buffering {
            let timing = &self.paint_timing;
            let (pending, weighted) = timing.layout_shift_pointerdown_pending.get();
            timing
                .layout_shift_pointerdown_pending
                .set((pending + score, weighted + weighted_score));
            return;
        }
        self.ReportLayoutShift(start_time, score, weighted_score, sources);
    }

    /// LayoutShiftTracker::NotifyInput's release of the pointerdown buffer
    /// (layout_shift_tracker.cc:752-758): a positive buffered score is
    /// reported, after the releasing input updated the exclusion state.
    pub(super) fn ReportBufferedLayoutShift(&self, start_time: interaction::events::TimeTicks) {
        let (score, weighted_score) = self.paint_timing.layout_shift_pointerdown_pending.take();
        if score > 0.0 {
            self.ReportLayoutShift(start_time, score, weighted_score, Vec::new());
        }
    }

    /// LayoutShiftTracker::ReportShift / SubmitPerformanceEntry
    /// (layout_shift_tracker.cc:634-706) for this frame's PrePaint shift
    /// `score`: the frame's input facts (HasRecentInput, LastInputTimestamp)
    /// from its Interaction, the cumulative scores, the attributions whose
    /// node is exposable, at Performance::now() (start_time, read by the
    /// caller from the Page's compositor clock). Blink: LocalFrameView owns
    /// its LayoutShiftTracker.
    fn ReportLayoutShift(
        &self,
        start_time: interaction::events::TimeTicks,
        score: f64,
        weighted_score: f64,
        sources: Vec<ReportedLayoutShiftSource>,
    ) {
        if score <= 0.0 {
            return;
        }
        let main = self;
        let input = main
            .Interaction()
            .and_then(|interaction| interaction.Query().LayoutShiftInput());
        let had_recent_input = input.is_some_and(|input| input.has_recent_input);
        let timing = &main.paint_timing;
        if !had_recent_input {
            timing.layout_shift_score.set(timing.layout_shift_score.get() + score);
            if weighted_score > 0.0 {
                timing
                    .layout_shift_weighted_score
                    .set(timing.layout_shift_weighted_score.get() + weighted_score);
            }
        }
        // TRACE_EVENT_INSTANT("loading", "LayoutShift", PerFrameTraceData).
        use browser_tracing::timeline as tl;
        tl::instant("loading", "LayoutShift", &|| {
            let impacted: Vec<_> = sources.iter().map(|s| {
                let a = &s.previous_rect;
                let b = &s.current_rect;
                tl::json!({"node_id":s.node, "old_rect":[a.x,a.y,a.width,a.height],
                        "new_rect":[b.x,b.y,b.width,b.height]})
            }).collect();
            tl::json!({"frame":tl::frame().id.to_string(),"data":{
                "score":score, "weighted_score_delta":weighted_score,
                "cumulative_score":timing.layout_shift_score.get(),
                "had_recent_input":had_recent_input,"impacted_nodes":impacted}})
        });
        let Some(window) = main.Window() else {
            return;
        };
        if !window.web_api.HasPerformanceTimeline() {
            return;
        }
        let sources = {
            let owner = main.document.borrow();
            let document = owner.GetDocument();
            sources
                .into_iter()
                .map(|mut source| {
                    source.node = source.node.filter(|id| {
                        document.FindNodeById(*id).is_some_and(|index| {
                            document.IsConnectedToDocument(index) && !document.IsInShadowTree(index)
                        })
                    });
                    source
                })
                .collect()
        };
        window.web_api.ReportPerformanceTimelineEntry(PerformanceTimelineReport::LayoutShift {
            start_time,
            value: score,
            had_recent_input,
            last_input_time: input
                .and_then(|input| input.most_recent_input_timestamp)
                .unwrap_or_else(interaction::events::TimeTicks::new),
            sources,
        });
    }
}
