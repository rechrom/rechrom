// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Private Style/Layout assembly for serialization.cc:783-824's nonordinary staging
//! document. This lifecycle has a fixed viewport and no resource/script loader,
//! Paint, Compositor, render target, scheduler, or Page presentation owner.
use dom::{Document, DOM};
use interaction::embedder::editing::{MarkupSanitizationHost, MarkupSanitizationLifecycle};
use interaction::embedder::editing::{FragmentError, MarkupStyleQueries, SerializeMarkupBody};
use layout::{LayoutEngine, values::ConstraintSpace};
use std::{cell::RefCell, rc::Rc};

pub(crate) struct BrowserMarkupSanitizationHost;
impl MarkupSanitizationHost for BrowserMarkupSanitizationHost {
    fn CreateLifecycle(&self, document: &DOM) -> Box<dyn MarkupSanitizationLifecycle> {
        // Source LocalFrameView uses 800x600 to avoid exposing host viewport
        // dimensions to unsanitized selectors and viewport-dependent CSS.
        let mut constraints = crate::CreateBrowserConstraints(800, 600);
        let mut fonts = font_engine::FontEngine::new(
            font_engine::mutation::FontContextVersion::default(),
            constraints.font_backend_factory.clone(),
        );
        fonts
            .Apply(font_engine::mutation::FontMutation::SetFaces(
                constraints.fonts.iter().cloned().collect(),
            ))
            .expect("staging font catalog");
        // This private document admits no URL/resource effects. Its already
        // decoded emergency face supplies ordinary shaping without I/O.
        constraints.font_queries = None;
        constraints.font_engine = Some(font_engine::FontEngineHandle::new(fonts));
        let font_metrics = Rc::new(crate::page::lifecycle::style_step::StyleFontMetricsResolver::new(
            &constraints,
        ));
        let style = style::StyleEngine::new(document);
        Box::new(StagingLifecycle {
            style: RefCell::new(style),
            layout: LayoutEngine::new(&crate::CreateLayoutRegistry()),
            constraints,
            font_metrics,
            environment_attached: false,
        })
    }
}
struct StagingLifecycle {
    style: RefCell<style::StyleEngine>,
    layout: LayoutEngine,
    constraints: ConstraintSpace,
    font_metrics: Rc<crate::page::lifecycle::style_step::StyleFontMetricsResolver>,
    // The staging frame's environment is fixed: it is attached to `style`
    // once (AttachStyleEnvironment), at the first update that owns the
    // Document mutably, and never changes afterwards.
    environment_attached: bool,
}
struct StagingStyleQueries<'a> {
    style: &'a RefCell<style::StyleEngine>,
    document: &'a Document,
}
impl MarkupStyleQueries for StagingStyleQueries<'_> {
    fn Query(
        &self,
        operation: cssom::editing_style::SerializationStyleOperation,
    ) -> Result<cssom::CSSInlineStyle, cssom::editing_style::EditingStyleError> {
        style::editing_style::QuerySerializationEditingStyle(
            &mut self.style.borrow_mut(),
            self.document,
            operation,
            None,
        )
    }
}
impl MarkupSanitizationLifecycle for StagingLifecycle {
    fn SerializeBodyWithInlineStyles(
        &mut self,
        document: &mut DOM,
        body: usize,
    ) -> Result<Vec<u16>, FragmentError> {
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        document.GetDocumentMut().UpdateSVGUseInstances();
        if !std::mem::replace(&mut self.environment_attached, true) {
            let mut media = crate::page::lifecycle::style_step::MediaValuesForLayout(
                &self.constraints,
                style::PreferredColorScheme::kLight,
                style::media_queries::forced_colors::ForcedColors::kNone,
            );
            media.scripting = style::media_queries::scripting::Scripting::kNone;
            let _ = crate::page::lifecycle::style_step::AttachStyleEnvironment(
                &mut self.style.borrow_mut(),
                document,
                &self.constraints,
                media,
                &self.font_metrics,
            );
        }
        let mut style = self.style.borrow_mut();
        style
            .Update(document)
            .map_err(|_| FragmentError::RequiresStyleSanitization)?;
        drop(style);
        crate::page::lifecycle::layout_step::LayoutDocumentWithEngineAtStage(
            &mut self.layout,
            document,
            &dom::UserInteractionState::default(),
            &self.constraints,
            layout::lifecycle::LayoutUpdateKind::Layout,
        );
        let document = &*document;
        let _document_lease = layout::lifecycle::DocumentLease::new(document.GetDocument());
        let output = self.layout.Query().Output().ok_or(FragmentError::ParseFailed)?;
        let styles = StagingStyleQueries {
            style: &self.style,
            document: document.GetDocument(),
        };
        SerializeMarkupBody(document.GetDocument(), output, &styles, body)
            .map_err(|error| match error {
                interaction::embedder::editing::SerializationError::UnsupportedResource => FragmentError::UnsupportedResource,
                _ => FragmentError::RequiresStyleSanitization,
            })
    }
    fn Shutdown(&mut self, document: &mut DOM) {
        // Document::Shutdown detaches Layout before detaching the Style owner.
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        crate::page::lifecycle::layout_step::DetachDocumentLayoutTreeWithEngine(&mut self.layout, document);
        let _ = self
            .style
            .borrow_mut()
            .Apply(document, style::mutation::StyleMutation::Detach);
    }
}
