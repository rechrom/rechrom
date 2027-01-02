// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Private Style/Layout assembly for serialization.cc:783-824's nonordinary staging
//! document. This lifecycle has a fixed viewport and no resource/script loader,
//! Paint, Compositor, render target, scheduler, or Page presentation owner.
use style::embedder::StyleEnvironment;
use style::queries::IStyleEngine;
use std::rc::{Rc, Weak};
use dom::{DOMLayoutMutations, Document, DOM};
use interaction::embedder::editing::{MarkupSanitizationHost, MarkupSanitizationLifecycle};
use interaction::embedder::editing::{FragmentError, MarkupStyleQueries, MarkupWriter};
use layout::mutation::LayoutMutation;
use layout::values::{FrameEnvironment, Size, ViewportGeometry};
use layout::LayoutEngine;
use std::cell::RefCell;
use std::sync::Arc;

/// Share the selected algorithms, never the source document's cache or outbox.
pub(crate) struct BrowserMarkupSanitizationHost(pub(crate) crate::FontComponents);
impl MarkupSanitizationHost for BrowserMarkupSanitizationHost {
    fn CreateLifecycle(&self, document: Weak<RefCell<DOM>>) -> Box<dyn MarkupSanitizationLifecycle> {
        // Source LocalFrameView uses 800x600 to avoid exposing host viewport
        // dimensions to unsanitized selectors and viewport-dependent CSS.
        let (width, height) = (800, 600);
        let environment = crate::frame_environment_for_view(
            width, height, self.0.clone(), None, Default::default(),
        );
        let mut fonts = font_engine::FontEngine::new(
            font_engine::mutation::FontContextVersion::default(),
            environment.font_components.clone(),
        );
        fonts
            .Apply(font_engine::mutation::FontMutation::SetFaces(
                crate::CreatePlatformFontCatalog().iter().cloned().collect(),
            ))
            .expect("staging font catalog");
        let fonts = font_engine::FontEngineHandle::new(fonts);
        // This private document admits no URL/resource effects (no system
        // font query outbox). Its already decoded emergency face supplies
        // ordinary shaping without I/O.
        let cache = Rc::new(std::cell::OnceCell::from(fonts.clone()));
        let environment = Arc::new(FrameEnvironment {
            font_queries: None,
            font_engine: Some(fonts),
            ..environment
        });
        let inputs = Rc::new(StyleEnvironment::default());
        let style = style::StyleEngine::new(
            document.clone(), inputs.clone(), Default::default(),
            Some(Rc::new(crate::FontMetricsEngine::new(cache.clone()))),
            Some(Rc::new(crate::TextMeasurementEngine::new(cache))),
            Some(Rc::new(browser_tracing::TracingProvider)),
            Rc::new(icu_text::UnicodeProvider),
        );
        Box::new(StagingLifecycle {
            document,
            style: Rc::new(RefCell::new(style)),
            inputs,
            layout: LayoutEngine::new(&crate::CreateLayoutRegistry()),
            environment,
            layout_size: Size { width: width.into(), height: height.into() },
            viewport: Some(crate::CreateViewportGeometry(width, height)),
            environment_attached: false,
        })
    }
}
struct StagingLifecycle {
    document: Weak<RefCell<DOM>>,
    style: Rc<RefCell<dyn IStyleEngine>>,
    inputs: Rc<StyleEnvironment>,
    layout: LayoutEngine,
    /// The staging frame's fixed environment and LocalFrameView size.
    environment: Arc<FrameEnvironment>,
    layout_size: Size,
    viewport: Option<ViewportGeometry>,
    // The staging frame's environment is fixed: its media facts reach
    // `style` and its environment and size reach `layout` once, at the first
    // update that owns the Document mutably, and never change afterwards.
    environment_attached: bool,
}
/// Both the live selection and the sanitization document lend their own
/// StyleEngine to the serializer. Check the module before borrowing either.
pub(crate) struct MarkupStyles<'a> {
    pub(crate) style: &'a RefCell<dyn style::queries::IStyleEngine>,
    pub(crate) document: &'a Document,
}
impl MarkupStyleQueries for MarkupStyles<'_> {
    fn Query(
        &self,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError> {
        style::editing_style::RequireEnabled()?;
        self.style.borrow_mut().as_mut()
            .Serialization(self.document, operation)
    }
}
impl MarkupSanitizationLifecycle for StagingLifecycle {
    fn WithMarkupView(
        &mut self,
        write: &MarkupWriter<'_, FragmentError>,
    ) -> Result<Vec<u16>, FragmentError> {
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let owner = self.document.upgrade().ok_or(FragmentError::ParseFailed)?;
        owner.borrow_mut().GetDocumentMut().UpdateSVGUseInstances();
        if !std::mem::replace(&mut self.environment_attached, true) {
            let document = owner.borrow();
            // LocalFrameView::SetLayoutSizeInternal and the frame's
            // environment for the staging LayoutView.
            self.layout.UpdateFrame(layout::mutation::FrameUpdate::Input(
                document.GetDocument(),
                LayoutMutation::SetFrameEnvironment(self.environment.clone()),
            ));
            self.layout.UpdateFrame(layout::mutation::FrameUpdate::Input(document.GetDocument(), LayoutMutation::FontCatalogChanged));
            self.layout.UpdateFrame(layout::mutation::FrameUpdate::SetLayoutSize { available_size: self.layout_size, viewport: self.viewport });
            let facts = crate::page::lifecycle::frame_environment::MediaFactsForLayoutSize(
                self.layout_size,
                self.viewport,
                &self.environment,
                style::PreferredColorScheme::kLight,
                style::media_queries::forced_colors::ForcedColors::kNone,
                // The staging Page's default Settings (no pointer devices).
                style::media_queries::web_preferences::PointerDeviceSettings::default(),
            );
            self.inputs.SetFrameMedia(&facts);
            let mut media =
                style::media_queries::media_values_cached::MediaValuesCachedData::FromFrame(&facts);
            media.scripting = style::media_queries::scripting::Scripting::kNone;
            self.inputs.SetMedia(media);
        }
        let changes = self.style.borrow_mut().RecalcStyle()
            .map_err(|_| FragmentError::RequiresStyleSanitization)?;
        if changes.font_pending {
            return Err(FragmentError::RequiresStyleSanitization);
        }
        // Document::UpdateStyleAndLayout's layout half to kLayoutClean: the
        // layout-tree stage, then LocalFrameView::UpdateLayout.
        {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            let mut document = owner.borrow_mut();
            document.UpdateLayoutTree(&mut self.layout, &dom::UserInteractionState::default());
            let _lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
            self.layout.Layout();
        }
        let document = owner.borrow();
        let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
        let output = self.layout.Query().Output().ok_or(FragmentError::ParseFailed)?;
        let styles = MarkupStyles {
            style: &self.style,
            document: document.GetDocument(),
        };
        write(document.GetDocument(), output, &styles)
    }
    fn Shutdown(&mut self) {
        // Document::Shutdown detaches Layout before detaching the Style owner.
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        if let Some(document) = self.document.upgrade() {
            document.borrow_mut().DetachLayoutTreeFromEngine(&mut self.layout);
        }
        self.style.borrow_mut().DidDetach();
    }
}

#[test]
fn markup_sanitization_recalculates_the_same_document_between_passes() {
    use std::cell::Cell;

    struct Writer(Cell<usize>);
    impl crate::IMarkupExportEngine for Writer {
        fn SerializeNode(&self, ctx: &crate::MarkupNodeContext<'_>) -> Vec<u16> {
            crate::MarkupExportEngine.SerializeNode(ctx)
        }

        fn SerializeRange(&self, ctx: &crate::MarkupRangeContext<'_>) -> crate::MarkupRangeResult {
            let pass = self.0.get();
            let target = ctx.document.FindElementByIdInTreeScope(ctx.document.Root(), "target").unwrap();
            let style = ctx.document.ResolvedStyleFor(target).unwrap().ComputedStyle().unwrap();
            assert_eq!(style.Width().Pixels(), [21., 37.][pass]);
            self.0.set(pass + 1);
            // A different stylesheet forces one more styled stabilization pass.
            let next = if pass == 0 {
                "<style>#target{width:37px}</style><div id=target>second</div>"
            } else {
                "done"
            };
            Ok(next.encode_utf16().collect())
        }
    }

    crate::test_thread::run(|| {
        let _heap = foundation::LayoutHeapScope::new();
        let writer = Writer(Cell::new(0));
        let markup: Vec<_> = "<style>#target{width:21px}</style><div id=target>first</div>"
            .encode_utf16().collect();
        let result = document_fragments::CreateStrictlyProcessedMarkupWithContext(
            &writer, &BrowserMarkupSanitizationHost(Default::default()),
            &markup, 0, markup.len(), "", interaction::embedder::editing::ResolveUrls::None,
        ).unwrap().unwrap();
        assert_eq!(writer.0.get(), 2);
        assert_eq!(String::from_utf16_lossy(&result), "done");
    });
}
