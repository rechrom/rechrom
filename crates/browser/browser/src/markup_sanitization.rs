// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Private Style/Layout assembly for serialization.cc:783-824's nonordinary staging
//! document. This lifecycle has a fixed viewport and no resource/script loader,
//! Paint, Compositor, render target, scheduler, or Page presentation owner.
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
    fn CreateLifecycle(&self, document: &DOM) -> Box<dyn MarkupSanitizationLifecycle> {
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
        let environment = Arc::new(FrameEnvironment {
            font_queries: None,
            font_engine: Some(fonts),
            ..environment
        });
        let style = style::StyleEngine::new(document, Default::default());
        Box::new(StagingLifecycle {
            style: RefCell::new(style),
            layout: LayoutEngine::new(&crate::CreateLayoutRegistry()),
            environment,
            layout_size: Size { width: width.into(), height: height.into() },
            viewport: Some(crate::CreateViewportGeometry(width, height)),
            environment_attached: false,
        })
    }
}
struct StagingLifecycle {
    style: RefCell<style::StyleEngine>,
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
        let mut result = None;
        self.style.borrow_mut().UpdateTree(style::mutation::StyleTreeUpdate::Serialization {
            document: self.document, operation, result: &mut result,
        });
        result.expect("style engine must answer a serialization request")
    }
}
impl MarkupSanitizationLifecycle for StagingLifecycle {
    fn WithMarkupView(
        &mut self,
        document: &mut DOM,
        write: &MarkupWriter<'_, FragmentError>,
    ) -> Result<Vec<u16>, FragmentError> {
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        document.GetDocumentMut().UpdateSVGUseInstances();
        if !std::mem::replace(&mut self.environment_attached, true) {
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
            let mut style = self.style.borrow_mut();
            // First mutable access to this staging document. Attach its own
            // FontCache before the first style query, as in the Page lifecycle.
            if let Some(fonts) = &self.environment.font_engine {
                let _ = style.Apply(
                    document,
                    style::mutation::StyleMutation::AttachFontEngine(fonts.clone()),
                );
            }
            // LayoutTheme's metrics and the frame's MediaValues; the staging
            // document runs no script (MediaValues::CalculateScripting).
            let _ = style.Apply(
                document,
                style::mutation::StyleMutation::FrameMediaChanged(&facts),
            );
            let mut media =
                style::media_queries::media_values_cached::MediaValuesCachedData::FromFrame(&facts);
            media.scripting = style::media_queries::scripting::Scripting::kNone;
            let _ = style.Apply(document, style::mutation::StyleMutation::MediaChanged(media));
        }
        let mut style = self.style.borrow_mut();
        style
            .Update(document)
            .map_err(|_| FragmentError::RequiresStyleSanitization)?;
        drop(style);
        // Document::UpdateStyleAndLayout's layout half to kLayoutClean: the
        // layout-tree stage, then LocalFrameView::UpdateLayout.
        {
            let mut heap = foundation::LayoutHeapScope::new();
            heap.DeferCollection();
            document.UpdateLayoutTree(&mut self.layout, &dom::UserInteractionState::default());
            let _lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
            self.layout.Layout();
        }
        let document = &*document;
        let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
        let output = self.layout.Query().Output().ok_or(FragmentError::ParseFailed)?;
        let styles = MarkupStyles {
            style: &self.style,
            document: document.GetDocument(),
        };
        write(document.GetDocument(), output, &styles)
    }
    fn Shutdown(&mut self, document: &mut DOM) {
        // Document::Shutdown detaches Layout before detaching the Style owner.
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        document.DetachLayoutTreeFromEngine(&mut self.layout);
        let _ = self
            .style
            .borrow_mut()
            .Apply(document, style::mutation::StyleMutation::Detach);
    }
}
