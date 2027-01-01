//! Exercise object and formatting dispatch through the same host choice.
use super::*;
use layout::registry::{
    IInlineFormattingEngine, IInlineLayoutEngine, ILineLayoutEngine, InlineFormattingEngine,
    InlineLayoutEngine, InlineLayoutParams, InlineMeasureParams, LineLayoutEngine,
    LineLayoutParams, TextDiffRange,
};
use std::sync::atomic::Ordering::Relaxed;

#[derive(Default)]
struct Calls {
    prepares: AtomicUsize,
    line_limit: std::sync::atomic::AtomicI32,
    creates: AtomicUsize,
    counter_creates: AtomicUsize,
    quote_creates: AtomicUsize,
    quote_updates: AtomicUsize,
    measures: AtomicUsize,
    layouts: AtomicUsize,
    continuations: AtomicUsize,
    reused_lines: AtomicUsize,
    paragraphs: AtomicUsize,
    measured_scale: std::sync::atomic::AtomicU32,
    scaled_paragraphs: AtomicUsize,
    combined: AtomicUsize,
    combine_creations: AtomicUsize,
    combine_widths: std::sync::Mutex<Vec<f64>>,
    reads: AtomicUsize,
    decline_edits: std::sync::atomic::AtomicBool,
    edits: std::sync::Mutex<Vec<(TextDiffRange, bool)>>,
}

struct InlineProbe<T> {
    inner: T,
    calls: Arc<Calls>,
    extra: i32,
}

impl<'a, T: IInlineLayoutEngine>
    ILayoutAlgorithmEngine<InlineLayoutParams<'a>, InlineMeasureParams<'a>> for InlineProbe<T>
{
    fn PerformanceOwner(&self) -> &'static str {
        self.inner.PerformanceOwner()
    }
    fn Layout(&self, input: InlineLayoutParams<'a>) -> *const LayoutResult {
        self.calls.layouts.fetch_add(1, Relaxed);
        if !input.break_token.is_null() {
            self.calls.continuations.fetch_add(1, Relaxed);
        }
        self.inner.Layout(input)
    }
    fn Measure(&self, input: InlineMeasureParams<'a>) -> MinMaxSizesResult {
        self.calls.measures.fetch_add(1, Relaxed);
        let mut result = self.inner.Measure(input);
        result.sizes.max_size += LayoutUnit::from_signed(self.extra);
        result
    }
}

impl ILineLayoutEngine for InlineProbe<LineLayoutEngine> {}

impl<'a> ILayoutAlgorithmEngine<LineLayoutParams<'a>, InlineMeasureParams<'a>, ()>
    for InlineProbe<LineLayoutEngine>
{
    fn PerformanceOwner(&self) -> &'static str {
        self.inner.PerformanceOwner()
    }

    fn Measure(&self, input: InlineMeasureParams<'a>) -> MinMaxSizesResult {
        self.calls.measures.fetch_add(1, Relaxed);
        let mut result = self.inner.Measure(input);
        result.sizes.max_size += LayoutUnit::from_signed(self.extra);
        result
    }

    fn Layout(&self, mut input: LineLayoutParams<'a>) {
        self.calls.layouts.fetch_add(1, Relaxed);
        if input.IsContinuation() {
            self.calls.continuations.fetch_add(1, Relaxed);
        }
        let limit = self.calls.line_limit.load(Relaxed);
        if limit > 0 {
            input.OverrideAvailableWidth(LayoutUnit::from_signed(limit));
        }
        self.inner.Layout(input)
    }
}

impl ILayoutObjectFactory for InlineProbe<InlineLayoutEngine> {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        self.calls.creates.fetch_add(1, Relaxed);
        if creation.counter.is_some() {
            self.calls.counter_creates.fetch_add(1, Relaxed);
        }
        self.inner.Create(creation, style)
    }
}

impl layout::registry::IInlineLayoutObjectEngine for InlineProbe<InlineLayoutEngine> {
    fn CreateQuote(&self, kind: layout::registry::QuoteType) -> *mut layout::registry::LayoutQuote {
        self.calls.quote_creates.fetch_add(1, Relaxed);
        self.inner.CreateQuote(kind)
    }

    fn UpdateQuoteText(&self, quote: &mut layout::registry::LayoutQuote) {
        self.calls.quote_updates.fetch_add(1, Relaxed);
        // Select the inner pair without changing the depth seen by
        // the next item in this margin.
        let depth = quote.GetDepth();
        quote.SetDepth(depth + 1);
        self.inner.UpdateQuoteText(quote);
        quote.SetDepth(depth);
    }

    fn InsertInlineTextChild(
        &self,
        parent: &mut LayoutObject,
        child: &mut LayoutObject,
        before: *mut LayoutObject,
    ) -> bool {
        self.inner.InsertInlineTextChild(parent, child, before)
    }
    fn UpdateInlineStyle(
        &self,
        block: &mut layout::registry::LayoutBlockFlow,
        old_style: *const layout::registry::ComputedStyle,
        new_style: &layout::registry::ComputedStyle,
    ) {
        self.inner.UpdateInlineStyle(block, old_style, new_style)
    }
    fn UpdateAnonymousTextCombineStyle(
        &self,
        child: &mut LayoutObject,
        builder: &mut layout::registry::ComputedStyleBuilder,
    ) {
        let creating = child.Parent().is_null();
        let height = builder.FontHeight();
        self.inner.UpdateAnonymousTextCombineStyle(child, builder);
        if creating {
            self.calls.combine_creations.fetch_add(1, Relaxed);
        } else if height > LayoutUnit::default() {
            assert_eq!(builder.Width().Pixels(), height.ToFloat());
            let width = height + LayoutUnit::from_signed(self.extra);
            if self.extra != 0 {
                let fixed = foundation::Length::Fixed(width.ToFloat());
                builder.SetMinWidth(&fixed);
                builder.SetWidth(&fixed);
                builder.SetMaxWidth(&fixed);
            }
            self.calls
                .combine_widths
                .lock()
                .unwrap()
                .push(width.ToDouble());
        }
    }
    fn AdjustCombinedTextStyle(&self, builder: &mut layout::registry::ComputedStyleBuilder) {
        self.inner.AdjustCombinedTextStyle(builder)
    }
    fn IsTextFragmentSelected(&self, text: &layout::registry::LayoutText) -> bool {
        self.inner.IsTextFragmentSelected(text)
    }
    fn TextFragmentSelectionFacts(
        &self,
        text: &layout::registry::LayoutText,
    ) -> layout::registry::TextFragmentSelectionFacts {
        self.inner.TextFragmentSelectionFacts(text)
    }
    fn AdjustTextCombineBoundingBox(
        &self,
        object: &LayoutObject,
        rect: &foundation::PhysicalRect,
    ) -> foundation::PhysicalRect {
        self.inner.AdjustTextCombineBoundingBox(object, rect)
    }
    fn RecalcTextCombineContentsInkOverflow(
        &self,
        object: &LayoutObject,
        cursor: &layout::registry::InlineCursor,
    ) -> foundation::PhysicalRect {
        self.inner
            .RecalcTextCombineContentsInkOverflow(object, cursor)
    }
}

impl IInlineLayoutEngine for InlineProbe<InlineLayoutEngine> {
    fn ReuseLines(
        &self,
        node: &layout::registry::InlineNode,
        previous: &layout::registry::PhysicalBoxFragment,
        builder: &mut layout::registry::BoxFragmentBuilder,
        lines_until_clamp: Option<i32>,
    ) -> Option<layout::registry::AddPreviousItemsResult> {
        let result = self
            .inner
            .ReuseLines(node, previous, builder, lines_until_clamp)?;
        self.calls
            .reused_lines
            .fetch_add(result.line_count as usize, Relaxed);
        Some(result)
    }
    fn LayoutParagraph(
        &self,
        container: &mut dyn layout::registry::IInlineContainer,
        node: &layout::registry::InlineNode,
        scale: Option<&layout::registry::ParagraphScale>,
    ) -> *const LayoutResult {
        self.calls.paragraphs.fetch_add(1, Relaxed);
        if let Some(scale) = scale.filter(|s| s.scale > 1.) {
            assert_eq!(
                scale.scale.to_bits(),
                self.calls.measured_scale.load(Relaxed)
            );
            self.calls.scaled_paragraphs.fetch_add(1, Relaxed);
        }
        self.inner.LayoutParagraph(container, node, scale)
    }
    fn MeasureParagraphScale(
        &self,
        node: &layout::registry::InlineNode,
        fragment: &layout::registry::PhysicalFragment,
        width: layout::registry::LayoutUnit,
    ) -> layout::registry::ParagraphScale {
        let result = self.inner.MeasureParagraphScale(node, fragment, width);
        self.calls
            .measured_scale
            .store(result.scale.to_bits(), Relaxed);
        result
    }
}

impl<T: IInlineFormattingEngine> IInlineFormattingEngine for InlineProbe<T> {
    fn TryUpdateText(
        &self,
        text: &mut layout::registry::LayoutText,
        replacement: &foundation::String,
        diff: &TextDiffRange,
    ) -> bool {
        let accepted = !self.calls.decline_edits.load(Relaxed)
            && self.inner.TryUpdateText(text, replacement, diff);
        self.calls.edits.lock().unwrap().push((*diff, accepted));
        accepted
    }
    fn PrepareLayoutIfNeeded(&self, node: &layout::registry::InlineNode) {
        self.calls.prepares.fetch_add(1, Relaxed);
        if node.IsTextCombine() {
            assert_eq!(
                node.Style().GetFontDescription().Orientation(),
                font_engine::description::FontOrientation::kHorizontal
            );
            self.calls.combined.fetch_add(1, Relaxed);
        }
        self.inner.PrepareLayoutIfNeeded(node)
    }
    fn GetOffsetMapping(
        &self,
        block: *mut layout::registry::LayoutBlockFlow,
    ) -> *const layout::registry::OffsetMapping {
        self.calls.reads.fetch_add(1, Ordering::Relaxed);
        self.inner.GetOffsetMapping(block)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Level {
    Inline,
    Formatting,
    Line,
}

fn inline_probe(calls: &Arc<Calls>, level: Level, extra: i32) -> Arc<dyn IInlineLayoutEngine> {
    match level {
        Level::Inline => Arc::new(InlineProbe {
            inner: InlineLayoutEngine::default(),
            calls: calls.clone(),
            extra,
        }),
        Level::Formatting => Arc::new(InlineLayoutEngine::new(
            Box::new(InlineProbe {
                inner: InlineFormattingEngine,
                calls: calls.clone(),
                extra: 0,
            }),
            Box::new(LineLayoutEngine),
        )),
        Level::Line => Arc::new(InlineLayoutEngine::new(
            Box::new(InlineFormattingEngine),
            Box::new(InlineProbe {
                inner: LineLayoutEngine,
                calls: calls.clone(),
                extra,
            }),
        )),
    }
}

fn inline_page(
    context: &crate::BrowserContext,
    calls: &Arc<Calls>,
    level: Level,
    extra: i32,
) -> Page {
    let inline = inline_probe(calls, level, extra);
    let registry = layout::CreateLayoutRegistry(layout::LayoutOptions {
        inline: Some(inline.clone()),
        ..Default::default()
    });
    assert_eq!(Arc::strong_count(&inline), 3);
    let mut rendering = styled_engines();
    rendering.initial.layout = Some(Rc::new(RefCell::new(layout::LayoutEngine::new(&registry))));
    drop(registry);
    assert_eq!(Arc::strong_count(&inline), 3);
    Page::new(PageConfig::new(context, 320., 200., rendering)).unwrap()
}

#[test]
fn inline_uses_the_same_package_contract_for_measurement_and_layout() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (level, extra) in [(Level::Inline, 4), (Level::Line, 11)] {
            let calls = Arc::new(Calls::default());
            let mut page = inline_page(&context, &calls, level, extra);
            let samples = || [&calls.measures, &calls.layouts].map(|n| n.load(Relaxed));
            for width in [41, 63] {
                let before = samples();
                page.ParseDocumentSource(&format!(
                    r#"<!doctype html><div id="parent" style="width:max-content"><span><span id="child"
                    style="display:inline-block;width:{width}px;height:12px"></span></span></div>"#
                )).unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                let clean = samples();
                assert!(
                    clean.into_iter().zip(before).all(|(a, b)| a > b),
                    "{before:?} -> {clean:?}"
                );
                assert_eq!(calls.creates.load(Relaxed) > 0, level == Level::Inline);
                let parent = id(&page.state, "parent");
                let child = id(&page.state, "child");
                assert_eq!(
                    geometry(&page.state, parent)[0].width,
                    f64::from(width + extra)
                );
                assert_eq!(geometry(&page.state, child)[0].width, f64::from(width));
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(samples(), clean);
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: child,
                    name: "style".into(),
                    value: format!("display:inline-block;width:{}px;height:12px", width + 10),
                    ..Default::default()
                })
                .unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert_eq!(
                    geometry(&page.state, parent)[0].width,
                    f64::from(width + 10 + extra)
                );
                assert!(samples()[0] > clean[0] && samples()[1] > clean[1]);
            }
            drop(page);
            assert_eq!(Arc::strong_count(&calls), 1);
        }
    });
}

#[test]
fn combined_digits_keep_their_horizontal_font_after_rebinding() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(Calls::default());
        let mut page = inline_page(&context, &calls, Level::Formatting, 0);
        for (mode, combine, expected) in [
            ("horizontal-tb", "all", false),
            ("vertical-rl", "all", true),
            ("vertical-rl", "none", false),
            ("vertical-lr", "all", true),
        ] {
            let before = calls.combined.load(Relaxed);
            page.ParseDocumentSource(&format!(
                r#"<!doctype html><div style="writing-mode:{mode};height:100px"><span
                style="text-combine-upright:{combine}">42</span></div>"#
            ))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(
                calls.combined.load(Relaxed) > before,
                expected,
                "{mode} {combine}"
            );
        }
    });
}

#[test]
fn combined_digits_use_the_selected_wrapper_width_after_font_resolution() {
    fn wrapper(cursor: layout::result::FragmentCursor<'_>) -> Option<(f64, f64)> {
        if unsafe { cursor.GetLayoutObject().as_ref() }.is_some_and(|o| o.IsLayoutTextCombine()) {
            return Some((
                cursor.Offset().left.ToDouble(),
                cursor.Size().width.ToDouble(),
            ));
        }
        cursor.Children().find_map(wrapper)
    }
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for extra in [0, 7] {
            let calls = Arc::new(Calls::default());
            let mut page = inline_page(&context, &calls, Level::Inline, extra);
            for mode in ["vertical-rl", "vertical-lr"] {
                let created = calls.combine_creations.load(Relaxed);
                page.ParseDocumentSource(&format!(
                    r#"<!doctype html><div style="writing-mode:{mode};height:120px;font:20px/36px sans-serif"><span id="digits" style="text-combine-upright:all">42</span></div>"#
                )).unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert!(calls.combine_creations.load(Relaxed) > created);
                let check = |page: &Page| {
                    let expected = *calls.combine_widths.lock().unwrap().last().unwrap();
                    let _lease = page.LeaseLayoutDocument().unwrap();
                    let layout = page.TryGetLayoutEngine().unwrap();
                    let query = layout.Query();
                    let root = query.Output().unwrap().FragmentRoot().unwrap();
                    let (x, width) = wrapper(root).unwrap();
                    assert_eq!(width, expected);
                    if extra == 0 {
                        assert_eq!(x, 0.);
                    }
                    width
                };
                let initial = check(&page);
                page.ApplyDOMMutation(DOMMutation {
                    mutation_type: DOMMutationType::kSetAttribute,
                    target_node_id: id(&page.state, "digits"),
                    name: "style".into(),
                    value: "text-combine-upright:all;font-size:32px".into(),
                    ..Default::default()
                })
                .unwrap();
                page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
                assert!(check(&page) > initial);
                calls.combine_widths.lock().unwrap().clear();
            }
            drop(page);
            assert_eq!(Arc::strong_count(&calls), 1);
        }
    });
}

#[test]
fn line_engine_breaks_between_items_without_resizing_the_inline_container() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (limit, height) in [(0, 12.), (30, 24.)] {
            let calls = Arc::new(Calls::default());
            calls.line_limit.store(limit, Relaxed);
            let mut page = inline_page(&context, &calls, Level::Line, 0);
            page.ParseDocumentSource(
                r#"<!doctype html><style>body{margin:0;font:0/0 sans-serif}
                span{display:inline-block;width:20px;height:12px;vertical-align:top}</style>
                <div id="box" style="width:44px"><span></span><span id="last"></span></div>"#,
            )
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let rect = geometry(&page.state, id(&page.state, "box"))[0];
            assert_eq!((rect.width, rect.height), (44., height));
            assert_eq!(calls.continuations.load(Relaxed) > 0, limit > 0);
            assert_eq!(calls.paragraphs.load(Relaxed), 0);
        }
    });
}

#[test]
fn inline_reuses_lines_and_reflows_after_a_late_change() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(Calls::default());
        let mut page = inline_page(&context, &calls, Level::Inline, 0);
        page.ParseDocumentSource(
            r#"<!doctype html><style>body{margin:0;font:0/0 sans-serif}
            span{display:inline-block;width:20px;height:12px;vertical-align:top}</style>
            <div id="box" style="width:44px"><span></span><br><span></span><br><span></span><br><span></span><span id="last"></span></div>"#
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(geometry(&page.state, id(&page.state, "box"))[0].height, 48.);
        assert!(calls.continuations.load(Relaxed) > 0);
        let old = calls.layouts.load(Relaxed);
        let reused = calls.reused_lines.load(Relaxed);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(calls.layouts.load(Relaxed), old);
        page.ApplyDOMMutation(DOMMutation {
            mutation_type: DOMMutationType::kSetAttribute,
            target_node_id: id(&page.state, "last"),
            name: "style".into(),
            value: "width:30px".into(),
            ..Default::default()
        })
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(geometry(&page.state, id(&page.state, "box"))[0].height, 60.);
        assert!(calls.layouts.load(Relaxed) > old);
        assert!(calls.reused_lines.load(Relaxed) > reused);
        drop(page);
        assert_eq!(Arc::strong_count(&calls), 1);
    });
}

#[test]
fn inline_receives_the_paragraph_scale_it_measured_for_mixed_text() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(Calls::default());
        let mut page = inline_page(&context, &calls, Level::Inline, 0);
        page.ParseDocumentSource(
            r#"<!doctype html><div style="width:240px;font:20px/40px sans-serif;white-space:pre;letter-spacing:1px;text-fit:grow consistent">abcαβγ</div>"#
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let scaled = calls.scaled_paragraphs.load(Relaxed);
        assert!(scaled > 0);
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        assert_eq!(calls.scaled_paragraphs.load(Relaxed), scaled);
    });
}

pub(super) fn text_id(page: &Page, value: &str) -> u64 {
    let main = main_document(&page.state);
    let owner = main.engines.document.borrow();
    let doc = owner.GetDocument();
    (0..doc.NodeCount())
        .map(|i| doc.Node(i))
        .find(|node| node.Data() == value)
        .unwrap()
        .Id()
}

pub(super) fn edit(page: &mut Page, node: u64, offset: usize, count: usize, value: &str) {
    page.ApplyDOMMutation(DOMMutation {
        mutation_type: DOMMutationType::kReplaceCharacterData,
        target_node_id: node,
        offset,
        count,
        value: value.into(),
        ..Default::default()
    })
    .unwrap();
    page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
}

#[test]
fn retained_edits_reach_the_selected_formatter_before_reattachment() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        for (level, decline) in [
            (Level::Inline, false),
            (Level::Formatting, false),
            (Level::Formatting, true),
        ] {
            let calls = Arc::new(Calls::default());
            calls.decline_edits.store(decline, Relaxed);
            let mut page = inline_page(&context, &calls, level, 0);
            let text = "abcdefghijklmnopqrstuvwxyz0123456789";
            page.ParseDocumentSource(&format!(
                "<!doctype html><div id='box' style='font:20px/20px sans-serif;width:max-content'>{text}</div>"
            )).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let node = text_id(&page, text);
            let width = |page: &Page| geometry(&page.state, id(&page.state, "box"))[0].width;
            let initial = width(&page);
            edit(&mut page, node, 12, 1, "WW");
            assert!(width(&page) > initial);
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(
                *calls.edits.lock().unwrap(),
                [(TextDiffRange::Replace(12, 1, 2), !decline)]
            );
            edit(&mut page, node, 0, 255, "hello");
            assert!(width(&page) < initial);
            read_mapping(&page);
            assert_eq!(
                *calls.edits.lock().unwrap(),
                [
                    (TextDiffRange::Replace(12, 1, 2), !decline),
                    (TextDiffRange::Replace(0, 37, 5), false),
                ]
            );
            drop(page);
            assert_eq!(Arc::strong_count(&calls), 1);
        }
    });
}

#[test]
fn inline_min_content_keeps_explicit_word_breaks_under_nowrap() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(Calls::default());
        let mut page = inline_page(&context, &calls, Level::Formatting, 0);
        page.ParseDocumentSource(
            r#"<!doctype html><style>
            div {width:min-content;white-space:nowrap}
            span {display:inline-block;width:34px;height:9px}
            span:last-child {width:23px}
            </style>
            <div id="explicit"><span></span><wbr><span></span></div>
            <div id="joined"><span></span><span></span></div>"#,
        )
        .unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let width = |name| geometry(&page.state, id(&page.state, name))[0].width;
        assert_eq!(width("explicit"), 34.);
        assert_eq!(width("joined"), 57.);
    });
}

#[test]
fn expanding_uppercase_matches_fresh_layout_after_an_edit() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let calls = Arc::new(Calls::default());
        let mut page = inline_page(&context, &calls, Level::Formatting, 0);
        page.ParseDocumentSource(
            "<!doctype html><style>div{width:max-content;text-transform:uppercase}</style>            <div id='fresh'>Straße</div><div id='edited'>Straxe</div><div id='expanded'>STRASSE</div>"
        ).unwrap();
        page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
        let node = text_id(&page, "Straxe");
        edit(&mut page, node, 4, 1, "ß");
        let width = |name| geometry(&page.state, id(&page.state, name))[0].width;
        assert_eq!(width("fresh"), width("expanded"));
        assert_eq!(width("edited"), width("expanded"));
        assert_eq!(
            *calls.edits.lock().unwrap(),
            [(TextDiffRange::Replace(4, 1, 1), false)]
        );
    });
}

fn read_mapping(page: &Page) {
    let text = text_id(page, "hello");
    // As in Page::Dispatch, a lazy editing query may allocate a mapping.
    let mut heap = foundation::LayoutHeapScope::new();
    heap.DeferCollection();
    let _lease = page.LeaseLayoutDocument().unwrap();
    let layout = page.TryGetLayoutEngine().unwrap();
    let query = layout.Query();
    let node = query.Output().unwrap().Node(text).unwrap();
    assert!(node.EditingFindMapping().is_some());
}

#[test]
fn editing_uses_the_document_inline_engine_after_another_page_ran_layout() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let create = |level| {
            let calls = Arc::new(Calls::default());
            let mut page = inline_page(&context, &calls, level, 0);
            page.ParseDocumentSource("<!doctype html><p>hello</p>")
                .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            (page, calls)
        };
        let (first, a) = create(Level::Inline);
        let (second, b) = create(Level::Formatting);
        for (page, own, other) in [(&first, &a, &b), (&second, &b, &a)] {
            let initial = own.reads.load(Relaxed);
            let untouched = other.reads.load(Relaxed);
            read_mapping(page);
            assert!(own.reads.load(Relaxed) > initial);
            assert_eq!(other.reads.load(Relaxed), untouched);
        }
        drop((first, second));
        assert_eq!(Arc::strong_count(&a), 1);
        assert_eq!(Arc::strong_count(&b), 1);
    });
}

#[test]
#[should_panic(expected = "inline formatting and object construction must share the same engine")]
fn inline_rejects_unrelated_object_ownership() {
    let mut registry = layout::CreateLayoutRegistry(Default::default());
    registry.objects.inline = Some(Arc::new(InlineLayoutEngine::default()));
    let _ = layout::LayoutEngine::new(&registry);
}

#[test]
fn page_headers_measure_and_lay_out_through_the_selected_inline_layers() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut baseline = None;
        for (level, extra) in [
            (Level::Line, 0),
            (Level::Inline, 12),
            (Level::Formatting, 0),
            (Level::Line, 12),
        ] {
            let calls = Arc::new(Calls::default());
            let mut page = inline_page(&context, &calls, level, extra);
            page.ParseDocumentSource(
                r#"<!doctype html><style>body{margin:0}
                @page{margin:20px;font:12px/16px sans-serif;
                    @top-left{content:"M"}
                    @top-right{content:"MMMM"}
                    @bottom-center{quotes:"[" "]" "(" ")";content:open-quote counter(page) "/" counter(pages) close-quote}}
                </style><div style="height:8px"></div>"#,
            )
            .unwrap();
            page.SetPrintPageArea(Some(Size {
                width: 240.,
                height: 120.,
            }))
            .unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let used = || match level {
                Level::Formatting => vec![calls.prepares.load(Relaxed)],
                Level::Inline => vec![
                    calls.measures.load(Relaxed),
                    calls.layouts.load(Relaxed),
                    calls.paragraphs.load(Relaxed),
                ],
                Level::Line => vec![calls.measures.load(Relaxed), calls.layouts.load(Relaxed)],
            };
            let initial = used();
            assert!(initial.iter().all(|&n| n > 0), "{initial:?}");
            assert_eq!(calls.creates.load(Relaxed) > 0, level == Level::Inline);
            assert_eq!(
                calls.counter_creates.load(Relaxed) > 0,
                level == Level::Inline
            );
            let created = calls.quote_creates.load(Relaxed);
            assert_eq!(created > 0, level == Level::Inline);
            assert!(calls.quote_updates.load(Relaxed) >= created);
            let footer = if level == Level::Inline {
                "(1/1)"
            } else {
                "[1/1]"
            };
            let text = super::paged::margin_texts(&page);
            assert!(text[0].ends_with(footer), "{text:?}");
            let rects = super::paged::margin_rects(&page);
            assert_eq!(rects[0].len(), 3);
            let width = rects[0][0][2];
            if let Some(ordinary) = baseline {
                // Extra intrinsic width changes how M and MMMM split the edge.
                if extra > 0 {
                    assert!(width > ordinary, "{width} vs {ordinary}");
                } else {
                    assert_eq!(width, ordinary);
                }
            } else {
                baseline = Some(width);
            }
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(used(), initial);
            assert_eq!(calls.quote_creates.load(Relaxed), created);
        }
    });
}

#[test]
fn math_tokens_use_the_selected_inline_and_line_engines() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::with_script_provider(None);
        let mut operator_reference = None;
        let mut reference = None;
        for (level, extra) in [(Level::Inline, 0), (Level::Inline, 4), (Level::Line, 11)] {
            let calls = Arc::new(Calls::default());
            let mut page = optional::host_page(
                &context,
                layout::LayoutOptions {
                    inline: Some(inline_probe(&calls, level, extra)),
                    mathml: Some(Arc::new(layout::registry::MathMLLayoutEngine)),
                    ..Default::default()
                },
            );
            page.ParseDocumentSource(
                r#"<!doctype html><math id="root" display="block" style="width:max-content;font-size:20px">
                <mtext id="token">hello</mtext></math>"#,
            ).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let rect = |page: &Page, name| geometry(&page.state, id(&page.state, name))[0].clone();
            let token = rect(&page, "token");
            assert!(token.width > 0. && token.height > 0.);
            assert_eq!(
                token.width,
                *reference.get_or_insert(token.width) + f64::from(extra)
            );
            assert_eq!(rect(&page, "root").width, token.width);
            let sample = || [&calls.measures, &calls.layouts].map(|n| n.load(Relaxed));
            let initial = sample();
            assert!(initial.into_iter().all(|count| count > 0));
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            assert_eq!(sample(), initial);
            let text = text_id(&page, "hello");
            edit(&mut page, text, 5, 0, "gg");
            assert!(rect(&page, "token").width > token.width);
            assert!(sample()
                .into_iter()
                .zip(initial)
                .all(|(new, old)| new > old));

            // Operator spacing belongs to the row. Altering the selected
            // child's advance must change the token by exactly that amount.
            let before = sample();
            page.ParseDocumentSource(
                r#"<!doctype html><math id="root" display="block" style="width:max-content;font-size:18px">
                <mo id="op">+</mo></math>"#,
            ).unwrap();
            page.UpdateLayout(LayoutUpdateKind::Paint).unwrap();
            let op = rect(&page, "op");
            assert_eq!(
                op.width,
                *operator_reference.get_or_insert(op.width) + f64::from(extra)
            );
            assert_eq!(rect(&page, "root").width, op.width + 8.);
            assert!(sample().into_iter().zip(before).all(|(new, old)| new > old));
            drop(page);
            assert_eq!(Arc::strong_count(&calls), 1);
        }
    });
}
