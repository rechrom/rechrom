//! Source Canvas2D factory assembly. The host lends the same DOM canvas owner
//! and current Layout attachment; recorder and PaintOp decisions stay in their
//! owning Canvas and Raster packages.
use super::FrameDocument;
use canvas::{
    canvas_2d::{Canvas2DContextFactory, Canvas2DHost, Canvas2DShapedText},
    canvas_rendering_context_2d_state::Canvas2DFont,
    canvas_style::CanvasColor,
    child_paint_record::{CanvasRecordWithSnapshots, CanvasSnapshotReplacement},
    draw_element_image::{DrawElementImageError, DrawElementImageGeometryHost},
    CanvasElementIdentity, PublishedCanvasChildRecord,
};
use std::{
    collections::BTreeMap,
    rc::{Rc, Weak},
    sync::Arc,
};

mod canvas_font;

struct PageCanvas2DHost {
    // The canvas's Document: once it is no longer its frame's current
    // Document, the canvas reaches no Page.
    document: Weak<FrameDocument>,
    canvas: canvas::CanvasElementIdentity,
    /// The canvas element's DOM node id (its computed style supplies the
    /// font base, `currentcolor` and `direction: inherit`).
    canvas_node: u64,
    geometry: Rc<dom::persistent_document::DOMCanvasDrawElementGeometry>,
}
impl PageCanvas2DHost {
    /// The canvas's Document while it is its frame's current Document
    /// (LocalFrame::GetDocument).
    fn Document(&self) -> Option<Rc<FrameDocument>> {
        let document = self.document.upgrade()?;
        let current = document.Frame()?.CurrentDocument()?;
        Rc::ptr_eq(&document, &current).then_some(document)
    }
}
impl DrawElementImageGeometryHost for PageCanvas2DHost {
    fn CanvasIdentity(&self) -> CanvasElementIdentity {
        self.canvas
    }
    fn VerifyElementEligibility(
        &self,
        element: CanvasElementIdentity,
    ) -> Result<(), DrawElementImageError> {
        self.geometry.VerifyElementEligibility(element)
    }
    fn UpdateDrawnElementGeometry(
        &self,
        element: CanvasElementIdentity,
        transform: gfx::Transform,
        hit_order: bool,
    ) {
        self.geometry
            .UpdateDrawnElementGeometry(element, transform, hit_order);
    }
}
impl Canvas2DHost for PageCanvas2DHost {
    fn HasDocumentView(&self) -> bool {
        self.Document()
            .is_some_and(|document| document.engines.document.borrow().GetDocument().IsActive())
    }
    fn CanvasDrawElementEnabled(&self) -> bool {
        self.Document().is_some_and(|document| {
            document.engines
                .document
                .borrow()
                .GetDocument()
                .CanvasRuntimeFeatures()
                .0
        })
    }
    fn ElementCanvasTransformEnabled(&self) -> bool {
        self.Document().is_some_and(|document| {
            document.engines
                .document
                .borrow()
                .GetDocument()
                .CanvasRuntimeFeatures()
                .1
        })
    }
    fn GetChildPaintRecord(
        &self,
        element: CanvasElementIdentity,
    ) -> Option<PublishedCanvasChildRecord> {
        let document = self.Document()?;
        let mut record = document.engines
            .document
            .borrow()
            .GetDocument()
            .CanvasChildPaintRecord(element)?;
        let replacements =
            document.SnapshotCanvasCustomData(|visitor| record.record.VisitCustomData(visitor));
        record.record = Arc::new(CanvasRecordWithSnapshots {
            source: record.record,
            replacements,
        });
        Some(record)
    }
    fn DidDraw(&self) {
        // The Page's paint resources are dirty and its next frame requested.
        if let Some(page) = self.Document().and_then(|document| document.Frame()?.Page()) {
            page.paint_resources_dirty.set(true);
            page.ScheduleFrame();
        }
    }
    /// CanvasRenderingContext2D::setFont: the canvas element's computed
    /// FontDescription is the base when it has one (StyleEngine::
    /// ComputeFont), else the "10px sans-serif" default style
    /// (CanvasFontCache::GetFontUsingDefaultStyle).
    fn ResolveFont(&self, font: &str) -> Option<Canvas2DFont> {
        let document = self.document.upgrade()?;
        let owner = document.engines.document.borrow();
        let tree = owner.GetDocument();
        let style_of = |node: usize| {
            tree.ResolvedStyleFor(node)
                .map(|resolved| unsafe { &*resolved.computed_style_owner.Get() })
        };
        let root_size = tree
            .DocumentElement()
            .and_then(style_of)
            .map_or(16.0, |style| style.ComputedFontSize());
        let canvas_style = tree
            .FindNodeById(self.canvas_node)
            .filter(|node| tree.IsConnectedToDocument(*node))
            .and_then(style_of);
        match canvas_style {
            Some(style) => canvas_font::ResolveCanvasFont(
                font,
                Some(style.GetFontDescription()),
                style.ComputedFontSize(),
                root_size,
            ),
            None => canvas_font::ResolveCanvasFont(
                font,
                None,
                canvas_font::DEFAULT_CANVAS_FONT_SIZE,
                root_size,
            ),
        }
    }
    /// PlainTextPainter over the document's FontEngine ([`ShapeCanvasText`]).
    fn ShapeText(
        &self,
        font: &Canvas2DFont,
        text: &[u16],
        direction: foundation::TextDirection,
    ) -> Option<Canvas2DShapedText> {
        ShapeCanvasText(&self.document, font, text, direction)
    }
    /// The canvas element's computed `color` (CanvasRenderingContext2D::
    /// ParseColorOrCurrentColor); black without computed style.
    fn CurrentColor(&self) -> CanvasColor {
        self.WithCanvasStyle(|style| {
            let argb = style.GetCurrentColor(None).Rgb();
            let channel = |shift: u32| ((argb >> shift) & 0xff) as f32 / 255.0;
            CanvasColor {
                red: channel(16),
                green: channel(8),
                blue: channel(0),
                alpha: channel(24),
            }
        })
        .unwrap_or(CanvasColor::BLACK)
    }
    /// ToTextDirection for `direction: inherit`: the canvas element's
    /// computed direction.
    fn InheritedDirection(&self) -> foundation::TextDirection {
        self.WithCanvasStyle(|style| style.Direction())
            .unwrap_or(foundation::TextDirection::kLtr)
    }
}

/// PlainTextPainter over the document's FontEngine (Font::DrawBidiText's
/// shaping) and the primary font's metrics. A system-font miss is
/// completed through the Page's platform font service and the shape
/// retried (FontEngine's compute contract).
fn ShapeCanvasText(
    document: &Weak<FrameDocument>,
    font: &Canvas2DFont,
    text: &[u16],
    direction: foundation::TextDirection,
) -> Option<Canvas2DShapedText> {
    let document = document.upgrade()?;
    let engine = document.FontEngine()?;
    ShapeWithFontEngine(&engine, font, text, direction, &mut |engine, pending| {
        let Some(page) = document.Frame().and_then(|frame| frame.Page()) else {
            return false;
        };
        let mut provider = page.system_fonts.borrow_mut();
        CompletePendingFontQueries(engine, pending, &mut **provider)
    })
}

/// FontCache's platform half for one announced miss: the provider answers
/// each system query the compute call returned (the platform family
/// lookups a generic family such as `sans-serif` and its face opens need,
/// FontCache::GetFontPlatformData), then the glyph-fallback misses the
/// engine's collector recorded. Whether any lookup was answered (a miss
/// that only waits for a web font download cannot progress here).
fn CompletePendingFontQueries(
    engine: &font_engine::FontEngineHandle,
    pending: font_engine::FontPending,
    provider: &mut dyn font_engine::system::SystemFontProvider,
) -> bool {
    if pending.system_queries.is_empty() {
        return false;
    }
    engine.with_mut(|engine| {
        for request in pending.system_queries {
            let answer = provider.Resolve(&request);
            let response = font_engine::system::SystemFontResponse { request, answer };
            if engine
                .Apply(font_engine::mutation::FontMutation::SystemFontResponse(response))
                .is_err()
            {
                return false;
            }
        }
        engine.CompleteSystemQueries(provider).is_ok()
    })
}

/// PlainTextPainter over `engine` and the primary font's metrics, with the
/// FontEngine's compute contract: a pending system-font lookup is completed
/// through `complete` (the platform font service of the engine's owner) and
/// the call retried.
fn ShapeWithFontEngine(
    engine: &font_engine::FontEngineHandle,
    font: &Canvas2DFont,
    text: &[u16],
    direction: foundation::TextDirection,
    complete: &mut dyn FnMut(&font_engine::FontEngineHandle, font_engine::FontPending) -> bool,
) -> Option<Canvas2DShapedText> {
    use font_engine::{embedder::PlainTextPainter, FontCompute};
    // A family lookup, then its face open, then glyph fallback: a bounded
    // number of completions, then give up.
    for _ in 0..8 {
        let shaped = engine.with_mut(|engine| {
            let version = engine.Query().ContextVersion();
            let metrics = match engine.GetMetrics(&font.description, version) {
                FontCompute::Ready(metrics) => metrics,
                FontCompute::Pending(pending) => return Err(Some(pending)),
                FontCompute::Error(_) => return Err(None),
            };
            match PlainTextPainter::Shape(engine, text, &font.description, direction, true) {
                FontCompute::Ready(paint) => {
                    Ok((paint, metrics.FloatAscent(), metrics.FloatDescent()))
                }
                FontCompute::Pending(pending) => Err(Some(pending)),
                FontCompute::Error(_) => Err(None),
            }
        });
        match shaped {
            Ok((paint, ascent, descent)) => {
                return Some(Canvas2DShapedText {
                    paint: Rc::new(paint),
                    ascent,
                    descent,
                })
            }
            Err(None) => return None,
            Err(Some(pending)) => {
                if !complete(engine, pending) {
                    return None;
                }
            }
        }
    }
    None
}

/// The text services of an OffscreenCanvas on a dedicated worker thread:
/// the worker's own FontCache (Blink's WorkerGlobalScope has its own
/// FontSelector over the process FontCache; Rechrom's FontEngine is
/// thread-confined, so the worker builds one over the platform faces and
/// the platform font service, created on the worker thread). An
/// OffscreenCanvas has no element: setFont resolves over the default style
/// (CanvasFontCache::GetFontUsingDefaultStyle, 16px root), `currentcolor`
/// is black and `direction: inherit` is ltr.
struct WorkerCanvasTextHost {
    engine: font_engine::FontEngineHandle,
    system_fonts: std::cell::RefCell<Box<dyn font_engine::system::SystemFontProvider>>,
}
impl DrawElementImageGeometryHost for WorkerCanvasTextHost {
    fn CanvasIdentity(&self) -> CanvasElementIdentity {
        CanvasElementIdentity(0)
    }
    /// OffscreenCanvas::getElementTransform: "Elements cannot be drawn into
    /// an OffscreenCanvas."
    fn VerifyElementEligibility(
        &self,
        _element: CanvasElementIdentity,
    ) -> Result<(), DrawElementImageError> {
        Err(DrawElementImageError::OffscreenCanvas)
    }
    fn UpdateDrawnElementGeometry(
        &self,
        _element: CanvasElementIdentity,
        _transform: gfx::Transform,
        _hit_order: bool,
    ) {
    }
}
impl Canvas2DHost for WorkerCanvasTextHost {
    fn HasDocumentView(&self) -> bool {
        false
    }
    fn CanvasDrawElementEnabled(&self) -> bool {
        false
    }
    fn ElementCanvasTransformEnabled(&self) -> bool {
        false
    }
    fn GetChildPaintRecord(
        &self,
        _element: CanvasElementIdentity,
    ) -> Option<PublishedCanvasChildRecord> {
        None
    }
    /// The worker's canvas host reports draws itself.
    fn DidDraw(&self) {}
    fn ResolveFont(&self, font: &str) -> Option<Canvas2DFont> {
        canvas_font::ResolveCanvasFont(font, None, canvas_font::DEFAULT_CANVAS_FONT_SIZE, 16.0)
    }
    fn ShapeText(
        &self,
        font: &Canvas2DFont,
        text: &[u16],
        direction: foundation::TextDirection,
    ) -> Option<Canvas2DShapedText> {
        ShapeWithFontEngine(&self.engine, font, text, direction, &mut |engine, pending| {
            let mut provider = self.system_fonts.borrow_mut();
            CompletePendingFontQueries(engine, pending, &mut **provider)
        })
    }
}

/// WorkerThreadHost::CreateWorkerCanvasServices, called on the worker
/// thread: the 2D canvas raster backend factory and the worker's text
/// services over a new FontEngine (the platform faces, the system font
/// settings and a system font provider of the worker thread; a system-font
/// lookup completes on the worker thread itself).
pub fn CreateWorkerCanvasServices() -> webapi::WorkerCanvasServices {
    CreateWorkerCanvasServicesWithFonts(&platform::font::FontServices::default())
}

pub fn CreateWorkerCanvasServicesWithFonts(fonts: &platform::font::FontServices) -> webapi::WorkerCanvasServices {
    let mut engine = font_engine::FontEngine::new(
        font_engine::mutation::FontContextVersion::default(),
        fonts.engines.clone(),
    );
    let mutations = [
        font_engine::mutation::FontMutation::SetFaces(
            crate::prepared_font_catalog(fonts).iter().cloned().collect(),
        ),
        font_engine::mutation::FontMutation::SystemSettingsChanged(
            fonts.settings.clone(),
        ),
        font_engine::mutation::FontMutation::BindQueryCollector(Some(
            font_engine::system::FontQueryCollector::default(),
        )),
    ];
    let mut configured = true;
    for mutation in mutations {
        configured &= engine.Apply(mutation).is_ok();
    }
    let text = configured.then(|| {
        Rc::new(WorkerCanvasTextHost {
            engine: font_engine::FontEngineHandle::new(engine),
            system_fonts: std::cell::RefCell::new(
                (fonts.create_provider)(),
            ),
        }) as Rc<dyn Canvas2DHost>
    });
    webapi::WorkerCanvasServices {
        backend: Rc::new(raster::Canvas2DRasterBackendFactory::new(
            fonts.render,
        )),
        text,
    }
}

/// The Canvas2D host of an OffscreenCanvas in this Document's Window
/// (OffscreenCanvas as CanvasRenderingContextHost, offscreen_canvas.cc):
/// no canvas element, so fonts resolve over the default style
/// (CanvasFontCache::GetFontUsingDefaultStyle), `currentcolor` is black and
/// `direction: inherit` is the document element's direction (the
/// constructor's text_direction_ snapshot). An OffscreenCanvas with a
/// placeholder canvas (`placeholder`, its DOM node id) asks for a frame on
/// each draw, so the placeholder takes the pushed frame at the next
/// rendering opportunity (OffscreenCanvas::DidDraw -> SetNeedsBeginFrame).
struct PageOffscreenCanvas2DHost {
    document: Weak<FrameDocument>,
    placeholder: Option<u64>,
}
impl PageOffscreenCanvas2DHost {
    fn Document(&self) -> Option<Rc<FrameDocument>> {
        let document = self.document.upgrade()?;
        let current = document.Frame()?.CurrentDocument()?;
        Rc::ptr_eq(&document, &current).then_some(document)
    }
}
impl DrawElementImageGeometryHost for PageOffscreenCanvas2DHost {
    fn CanvasIdentity(&self) -> CanvasElementIdentity {
        CanvasElementIdentity(0)
    }
    /// OffscreenCanvas::getElementTransform: "Elements cannot be drawn into
    /// an OffscreenCanvas."
    fn VerifyElementEligibility(
        &self,
        _element: CanvasElementIdentity,
    ) -> Result<(), DrawElementImageError> {
        Err(DrawElementImageError::OffscreenCanvas)
    }
    fn UpdateDrawnElementGeometry(
        &self,
        _element: CanvasElementIdentity,
        _transform: gfx::Transform,
        _hit_order: bool,
    ) {
    }
}
impl Canvas2DHost for PageOffscreenCanvas2DHost {
    fn HasDocumentView(&self) -> bool {
        self.Document()
            .is_some_and(|document| document.engines.document.borrow().GetDocument().IsActive())
    }
    fn CanvasDrawElementEnabled(&self) -> bool {
        false
    }
    fn ElementCanvasTransformEnabled(&self) -> bool {
        false
    }
    fn GetChildPaintRecord(
        &self,
        _element: CanvasElementIdentity,
    ) -> Option<PublishedCanvasChildRecord> {
        None
    }
    fn DidDraw(&self) {
        if self.placeholder.is_none() {
            return;
        }
        if let Some(page) = self.Document().and_then(|document| document.Frame()?.Page()) {
            page.paint_resources_dirty.set(true);
            page.ScheduleFrame();
        }
    }
    fn ResolveFont(&self, font: &str) -> Option<Canvas2DFont> {
        let document = self.document.upgrade()?;
        let owner = document.engines.document.borrow();
        let tree = owner.GetDocument();
        let root_size = tree
            .DocumentElement()
            .and_then(|node| tree.ResolvedStyleFor(node))
            .map(|resolved| unsafe { &*resolved.computed_style_owner.Get() })
            .map_or(16.0, |style| style.ComputedFontSize());
        canvas_font::ResolveCanvasFont(font, None, canvas_font::DEFAULT_CANVAS_FONT_SIZE, root_size)
    }
    fn ShapeText(
        &self,
        font: &Canvas2DFont,
        text: &[u16],
        direction: foundation::TextDirection,
    ) -> Option<Canvas2DShapedText> {
        ShapeCanvasText(&self.document, font, text, direction)
    }
    fn InheritedDirection(&self) -> foundation::TextDirection {
        let Some(document) = self.document.upgrade() else {
            return foundation::TextDirection::kLtr;
        };
        let owner = document.engines.document.borrow();
        let tree = owner.GetDocument();
        tree.DocumentElement()
            .and_then(|node| tree.ResolvedStyleFor(node))
            .map(|resolved| unsafe { &*resolved.computed_style_owner.Get() }.Direction())
            .unwrap_or(foundation::TextDirection::kLtr)
    }
}

impl PageCanvas2DHost {
    /// Read the connected canvas element's computed style.
    fn WithCanvasStyle<R>(
        &self,
        read: impl FnOnce(&layout_style::style::computed_style::ComputedStyle) -> R,
    ) -> Option<R> {
        let document = self.document.upgrade()?;
        let owner = document.engines.document.borrow();
        let tree = owner.GetDocument();
        let node = tree
            .FindNodeById(self.canvas_node)
            .filter(|node| tree.IsConnectedToDocument(*node))?;
        let resolved = tree.ResolvedStyleFor(node)?;
        let style = unsafe { &*resolved.computed_style_owner.Get() };
        Some(read(style))
    }
}
impl FrameDocument {
    /// Visit only source-referenced CustomData, retaining actual canvas
    /// snapshots at this call. No document collection or display-list copy.
    pub(super) fn SnapshotCanvasCustomData(
        &self,
        visit: impl FnOnce(&mut dyn FnMut(u32)),
    ) -> BTreeMap<u32, CanvasSnapshotReplacement> {
        let mut replacements = BTreeMap::new();
        visit(&mut |id| {
            if replacements.contains_key(&id) {
                return;
            }
            let attached = self
                .Layout()
                .borrow()
                .Pointer()
                .HasLayoutObjectForNode(u64::from(id));
            let replacement = self.engines
                .document
                .borrow()
                .GetDocument()
                .CanvasSnapshotForCustomData(id, attached);
            replacements.insert(id, replacement);
        });
        replacements
    }

    /// CanvasRenderingContext2D::Factory (the "2d" factory modules/canvas
    /// registers for HTMLCanvasElement::GetCanvasRenderingContext).
    /// CanvasContextFactory::Create remains the actual family arbitration entry
    /// on HTMLCanvasElementState; its returned API handle aliases that context.
    /// The Window's bindings reach it through the `create_canvas_2d` door.
    pub(super) fn CreateCanvas2DContextFactory(
        self: &Rc<Self>,
        canvas_node: u64,
    ) -> Option<Canvas2DContextFactory> {
        let document = self.engines.document.borrow();
        let document = document.GetDocument();
        let node = document.FindNodeById(canvas_node)?;
        if !document.Node(node).IsHTMLElement("canvas") {
            return None;
        }
        let canvas = document.CanvasElementIdentity(node);
        let geometry = dom::persistent_document::DOMCanvasDrawElementGeometry::new(
            &self.engines.document.Handle(),
            node,
        );
        Some(Canvas2DContextFactory::new(
            Rc::new(PageCanvas2DHost {
                document: Rc::downgrade(self),
                canvas,
                canvas_node,
                geometry,
            }),
            Rc::new(raster::Canvas2DRasterBackendFactory::new(
                self.Frame()?.Page()?.font_render,
            )),
        ))
    }

    /// OffscreenCanvasRenderingContext2D::Factory (the "2d" factory
    /// modules/canvas registers for OffscreenCanvas::
    /// GetCanvasRenderingContext) for an OffscreenCanvas of this Document's
    /// Window; `placeholder` is its placeholder canvas's DOM node id, if any.
    /// The Window's bindings reach it through the
    /// `create_offscreen_canvas_2d` door.
    pub(super) fn CreateOffscreenCanvas2DContextFactory(
        self: &Rc<Self>,
        placeholder: Option<u64>,
    ) -> Option<Canvas2DContextFactory> {
        Some(Canvas2DContextFactory::new(
            Rc::new(PageOffscreenCanvas2DHost {
                document: Rc::downgrade(self),
                placeholder,
            }),
            Rc::new(raster::Canvas2DRasterBackendFactory::new(
                self.Frame()?.Page()?.font_render,
            )),
        ))
    }
}
