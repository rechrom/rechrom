//! Host-side completion of pure font cache misses, before layout publication.
#[cfg(test)]
use font_engine::FontEngine;
use font_engine::{
    FontEngineHandle,
    mutation::{FontContextVersion, FontMutation},
    system::{SystemFontProvider, SystemFontResponse},
};
use layout::values::ConstraintSpace;
use std::{cell::RefCell, rc::Rc};

pub(crate) struct SystemFontSession {
    engine: FontEngineHandle,
    provider: Rc<RefCell<Box<dyn SystemFontProvider>>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SystemFontCompletion {
    pub(crate) changed: bool,
    pub(crate) bindings_changed: bool,
}
impl SystemFontSession {
    #[cfg(test)]
    pub(crate) fn with_provider(provider: Box<dyn SystemFontProvider>) -> Self {
        Self::with_engine(
            FontEngineHandle::new(FontEngine::new(FontContextVersion::default(), None)),
            provider,
        )
    }
    pub(crate) fn with_engine(
        engine: FontEngineHandle,
        provider: Box<dyn SystemFontProvider>,
    ) -> Self {
        Self {
            engine,
            provider: Rc::new(RefCell::new(provider)),
        }
    }
    /// CSSFontSelector is Document-scoped; platform discovery/cache remains
    /// the same embedding service when DocumentLoader replaces a Document.
    pub(crate) fn ForDocument(&self, engine: FontEngineHandle) -> Self {
        Self {
            engine,
            provider: self.provider.clone(),
        }
    }
    /// Drains the document sequence's FontEngineMetrics accumulated since the
    /// previous frame (AGENTS.md 1.3). The Page calls it once per rendering
    /// opportunity; a recording also receives `FontEngine.Metrics.*`.
    pub(crate) fn TakeFontEngineMetrics(&self) -> font_engine::FontEngineMetrics {
        self.engine.with_mut(|engine| engine.TakeMetrics())
    }
    pub(crate) fn ContextVersion(&self) -> FontContextVersion {
        self.engine.with_mut(|engine| engine.Query().ContextVersion())
    }
    /// LocalFontFaceSource::IsLocalFontAvailable uses an exact unique-name
    /// query against this same platform font session (local_font_face_source.cc).
    pub(crate) fn ResolveUniqueName(
        &mut self,
        name: &str,
        constraints: &mut ConstraintSpace,
    ) -> Option<font_engine::description::FontFace> {
        let query = font_engine::system::SystemFontQuery::MatchUniqueName {
            name: name.to_owned(),
        };
        loop {
            let pending = self
                .engine
                .with_mut(|engine| engine.PrepareSystemQuery(query.clone()));
            if pending.system_queries.is_empty() {
                break;
            }
            for request in pending.system_queries {
                let answer = self.provider.borrow_mut().Resolve(&request);
                self.engine
                    .with_mut(|engine| {
                        engine.Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                            request,
                            answer,
                        }))
                    })
                    .expect("native unique-name response");
            }
        }
        constraints.fonts = self.engine.with_mut(|engine| engine.ResolvedFaces());
        self.engine
            .with_mut(|engine| engine.Query().ResolvedSystemMatch(&query))
    }
    /// Complete explicit synchronous FontEngine misses through the same native
    /// provider, used by source PlainTextPainter outside a Layout pass.
    pub(crate) fn CompletePending(
        &mut self,
        pending: font_engine::FontPending,
        constraints: &mut ConstraintSpace,
    ) -> Result<(), font_engine::FontError> {
        if !pending.resource_ids.is_empty() {
            // Web font loads cannot complete synchronously; the request's
            // family context lives with the caller's FontDescription.
            return Err(font_engine::FontError::NoUsableFont {
                families: Vec::new(),
                locale: String::new(),
                script: None,
            });
        }
        for request in pending.system_queries {
            let answer = self.provider.borrow_mut().Resolve(&request);
            self.engine.with_mut(|engine| {
                engine.Apply(FontMutation::SystemFontResponse(SystemFontResponse {
                    request,
                    answer,
                }))
            })?;
        }
        constraints.fonts = self.engine.with_mut(|engine| engine.ResolvedFaces());
        Ok(())
    }
    pub(crate) fn SetProvider(
        &mut self,
        mut provider: Box<dyn SystemFontProvider>,
        constraints: &mut ConstraintSpace,
    ) {
        self.EnvironmentChanged(constraints);
        provider.SetContextVersion(self.engine.with_mut(|engine| engine.Query().ContextVersion()));
        *self.provider.borrow_mut() = provider;
    }
    pub(crate) fn EnvironmentChanged(&mut self, constraints: &mut ConstraintSpace) {
        let version = FontContextVersion(
            self.engine
                .with_mut(|engine| engine.Query().ContextVersion())
                .0
                .checked_add(1)
                .expect("font context version exhausted"),
        );
        self.provider.borrow_mut().SetContextVersion(version);
        self.engine
            .with_mut(|engine| engine.Apply(FontMutation::EnvironmentChanged(version)))
            .expect("font environment mutation");
        constraints.fonts = self.engine.with_mut(|engine| engine.ResolvedFaces());
        if let Some(collector) = &constraints.font_queries {
            collector.Clear();
        }
    }
    /// Complete the pure query outbox and distinguish a primary binding change
    /// from contextual fallback ranks that only require text reshaping.
    pub(crate) fn CompletePass(
        &mut self,
        constraints: &mut ConstraintSpace,
    ) -> SystemFontCompletion {
        let mut trace = browser_tracing::span("font", "SystemFonts.CompletePass");
        let Some(collector) = &constraints.font_queries else {
            trace.set("queries", 0.0);
            return SystemFontCompletion::default();
        };
        let previous_revision = collector.Revision();
        let previous_binding_revision = collector.BindingRevision();
        self.engine
            .with_mut(|engine| {
                engine
                    .Apply(font_engine::mutation::FontMutation::BindQueryCollector(Some(
                        collector.clone(),
                    )))
                    .expect("query collector binding")
            });
        let queries = collector.Drain();
        trace.set("queries", queries.len() as f64);
        // An ordinary layout pass has no font-host work. Keep the exact shared
        // catalog generation already in ConstraintSpace and avoid rebuilding
        // or comparing any face metadata on the hot lifecycle path.
        if queries.is_empty() {
            return SystemFontCompletion::default();
        }
        let mut requests = 0usize;
        let mut opened_faces = 0usize;
        for query in queries {
            // Discovery and exact-open are the two protocol phases. Stop
            // after open so a real shaping retry, not this host, decides whether
            // the next contextual fallback candidate is needed.
            loop {
                let pending = self
                    .engine
                    .with_mut(|engine| engine.PrepareSystemQuery(query.clone()));
                if pending.system_queries.is_empty() {
                    break;
                }
                let opened = pending
                    .system_queries
                    .iter()
                    .any(|r| matches!(r.query, font_engine::system::SystemFontQuery::OpenFace { .. }));
                let mut admitted = false;
                for request in pending.system_queries {
                    let name = match &request.query {
                        font_engine::system::SystemFontQuery::MatchFamily { .. } => {
                            "SystemFonts.Resolve.MatchFamily"
                        }
                        font_engine::system::SystemFontQuery::MatchUniqueName { .. } => {
                            "SystemFonts.Resolve.MatchUniqueName"
                        }
                        font_engine::system::SystemFontQuery::MatchGeneric { .. } => {
                            "SystemFonts.Resolve.MatchGeneric"
                        }
                        font_engine::system::SystemFontQuery::Fallback { .. } => {
                            "SystemFonts.Resolve.Fallback"
                        }
                        font_engine::system::SystemFontQuery::OpenFace { .. } => {
                            "SystemFonts.Resolve.OpenFace"
                        }
                    };
                    let _resolve = browser_tracing::span("font", name);
                    let answer = self.provider.borrow_mut().Resolve(&request);
                    admitted |= matches!(&answer, font_engine::system::SystemFontAnswer::Face(face) if !face.bytes.is_empty());
                    requests += 1;
                    opened_faces += matches!(&answer, font_engine::system::SystemFontAnswer::Face(face) if !face.bytes.is_empty())
                        as usize;
                    self.engine
                        .with_mut(|engine| {
                            engine.Apply(FontMutation::SystemFontResponse(
                                SystemFontResponse { request, answer },
                            ))
                        })
                        .expect("host font response must match its pending request and version");
                }
                if opened && admitted {
                    break;
                }
            }
        }
        // FontFaceId in shaped/paint output is the index in FontEngine's
        // canonical catalog. Publish that exact order instead of incrementally
        // appending faces in a host-owned order.
        let resolved = self.engine.with_mut(|engine| engine.ResolvedFaces());
        let changed = constraints.fonts != resolved;
        constraints.fonts = resolved;
        let revision_changed = collector.Revision() != previous_revision;
        let bindings_changed = changed || collector.BindingRevision() != previous_binding_revision;
        trace.set("requests", requests as f64);
        trace.set("opened_faces", opened_faces as f64);
        trace.set("catalog_changed", changed as u8 as f64);
        trace.set("revision_changed", revision_changed as u8 as f64);
        trace.set("bindings_changed", bindings_changed as u8 as f64);
        SystemFontCompletion {
            changed: changed || revision_changed,
            bindings_changed,
        }
    }
}

/// The provisional result stays private to LayoutEngine. Font-sensitive caches
/// are invalidated through the existing constraints/document mutation gates;
/// only the final pass can reach measurement, container sizes, Paint or clients.
#[cfg(test)]
pub(crate) fn LayoutWithSystemFonts(
    layout: &mut layout::LayoutEngine,
    document: &mut dom::DOM,
    interaction: &dom::UserInteractionState,
    constraints: &mut ConstraintSpace,
    fonts: &mut SystemFontSession,
) {
    LayoutWithSystemFontsAtStage(
        layout,
        document,
        interaction,
        constraints,
        fonts,
        layout::lifecycle::LayoutUpdateKind::Paint,
    );
}

pub(crate) fn LayoutWithSystemFontsAtStage(
    layout: &mut layout::LayoutEngine,
    document: &mut dom::DOM,
    interaction: &dom::UserInteractionState,
    constraints: &mut ConstraintSpace,
    fonts: &mut SystemFontSession,
    purpose: layout::lifecycle::LayoutUpdateKind,
) -> bool {
    LayoutWithSystemFontsAtStageImpl(
        layout,
        document,
        interaction,
        constraints,
        fonts,
        purpose,
        false,
    )
}

/// Page has already attached the current DOM changes to the resident native
/// tree, released its borrows, and delivered synchronous attachment effects.
/// Start the first font/layout pass from that exact owner; retries still use
/// the ordinary synchronization path after font invalidation.
pub(crate) fn LayoutWithSystemFontsAtStageAfterTreeSynchronization(
    layout: &mut layout::LayoutEngine,
    document: &mut dom::DOM,
    interaction: &dom::UserInteractionState,
    constraints: &mut ConstraintSpace,
    fonts: &mut SystemFontSession,
    purpose: layout::lifecycle::LayoutUpdateKind,
) -> bool {
    LayoutWithSystemFontsAtStageImpl(
        layout,
        document,
        interaction,
        constraints,
        fonts,
        purpose,
        true,
    )
}

fn LayoutWithSystemFontsAtStageImpl(
    layout: &mut layout::LayoutEngine,
    document: &mut dom::DOM,
    interaction: &dom::UserInteractionState,
    constraints: &mut ConstraintSpace,
    fonts: &mut SystemFontSession,
    purpose: layout::lifecycle::LayoutUpdateKind,
    mut tree_synchronized: bool,
) -> bool {
    let mut updated = false;
    loop {
        // Chromium does not publish a provisional fragment tree while font
        // fallback is still resolving. Keep each retry on the resident source
        // tree, then export exactly once after the query outbox is stable.
        if tree_synchronized {
            crate::page::lifecycle::layout_step::LayoutDocumentWithEngineWithoutPublicationAfterSynchronization(
                layout,
                document.GetDocument(),
            );
            tree_synchronized = false;
        } else {
            crate::page::lifecycle::layout_step::LayoutDocumentWithEngineWithoutPublication(
                layout,
                document,
                interaction,
                constraints,
            );
        }
        let completion = fonts.CompletePass(constraints);
        if !completion.changed {
            // The last provisional pass is already the settled native
            // LayoutResult. Chromium publishes that same resident result when
            // the font fallback queue is empty; it does not lay out the whole
            // document once more merely to attach FragmentData for Paint.
            // Export and certify the existing owner directly. Keep the normal
            // layout entry as a defensive fallback if the resident result was
            // invalidated by an unexpected host mutation.
            // A measurement request (Document::UpdateStyleAndLayoutForNode)
            // ends at LayoutClean; only the paint lifecycle exports
            // fragment-local Paint data, once per frame.
            let finished = if purpose
                == layout::lifecycle::LayoutUpdateKind::Layout
            {
                layout.Update(document.GetDocument(), layout::lifecycle::Until::FinishProvisional).updated
            } else {
                layout
                    .Update(
                        document.GetDocument(),
                        layout::lifecycle::Until::PaintInputs(
                        layout::lifecycle::PrePaintInputUpdate::Document,
                    ))
                    .updated
            };
            if finished {
                updated = true;
            } else {
                updated |= crate::page::lifecycle::layout_step::LayoutDocumentWithEngineAtStage(
                    layout,
                    document,
                    interaction,
                    constraints,
                    purpose,
                );
            }
            break;
        }
        if !completion.bindings_changed {
            layout.Apply(
                document.GetDocument(),
                layout::mutation::LayoutMutation::FontFallbackChanged,
            );
        }
        // Chromium's font invalidation dirties text layout while retaining the
        // attached LayoutObject tree. The provider/catalog changed underneath
        // the same typed style inputs, so only geometry needs another pass.
        document.InvalidateLayoutGeometry();
    }
    updated
}

#[cfg(test)]
mod tests {
    use super::*;
    use font_engine::{
        description::{FontFace, FontFallbackRole},
        system::{
            FontQueryCollector, SystemFontAnswer, SystemFontFace, SystemFontFaceId, SystemFontQuery,
            SystemFontRequest,
        },
    };
    use std::{cell::RefCell, rc::Rc};
    struct Provider {
        calls: Rc<RefCell<Vec<SystemFontQuery>>>,
    }
    impl SystemFontProvider for Provider {
        fn Resolve(&mut self, request: &SystemFontRequest) -> SystemFontAnswer {
            self.calls.borrow_mut().push(request.query.clone());
            match &request.query {
                SystemFontQuery::MatchFamily { family, .. } if family == "RequestedFont" => {
                    SystemFontAnswer::Faces(vec![SystemFontFace {
                        id: SystemFontFaceId("test-exact".into()),
                        face: FontFace {
                            family: family.clone(),
                            ..Default::default()
                        },
                    }])
                }
                SystemFontQuery::OpenFace { .. } => SystemFontAnswer::Face(FontFace {
                    family: "Real Native Name".into(),
                    bytes: include_bytes!("../../../../../assets/fonts/Roboto-Regular.ttf")
                        .as_slice()
                        .into(),
                    ..Default::default()
                }),
                _ => SystemFontAnswer::Unavailable,
            }
        }
    }
    #[test]
    fn query_completion_preserves_alias_and_negative_answers_terminate() {
        crate::test_thread::run(|| {
            let calls = Rc::new(RefCell::new(vec![]));
            let mut session = SystemFontSession::with_provider(Box::new(Provider {
                calls: calls.clone(),
            }));
            let mut constraints = ConstraintSpace::default();
            let collector = FontQueryCollector::default();
            constraints.font_queries = Some(collector.clone());
            let query = SystemFontQuery::MatchFamily {
                family: "RequestedFont".into(),
                weight: 400.,
                italic: false,
                locale: "en".into(),
            };
            collector.Push(query.clone());
            assert!(session.CompletePass(&mut constraints).changed);
            assert_eq!(calls.borrow().len(), 2, "metadata then exact byte open");
            assert_eq!(constraints.fonts[0].family, "RequestedFont");
            assert!(!constraints.fonts[0].bytes.is_empty());
            collector.Push(query);
            assert!(!session.CompletePass(&mut constraints).changed);
            assert_eq!(calls.borrow().len(), 2, "known answers do not perform I/O");
            let missing = SystemFontQuery::MatchUniqueName {
                name: "no such face".into(),
            };
            collector.Push(missing.clone());
            assert!(!session.CompletePass(&mut constraints).changed);
            collector.Push(missing);
            assert!(!session.CompletePass(&mut constraints).changed);
            assert_eq!(
                calls.borrow().len(),
                3,
                "negative reply is terminal and cached"
            );
        });
    }
    #[test]
    fn layout_transaction_retries_before_exposing_final_font_resources() {
        crate::test_thread::run(|| {
            let calls = Rc::new(RefCell::new(vec![]));
            let mut fonts = SystemFontSession::with_provider(Box::new(Provider {
                calls: calls.clone(),
            }));
            let mut constraints = crate::CreateBrowserConstraints(320, 120);
            constraints.fonts[0].fallback_role = FontFallbackRole::kLastResort;
            let mut document = html_parser::html_parser::ParseHTML(
                "<style>div{font:16px RequestedFont}</style><div>office</div>",
            );
            document.GetDocumentMut().AppendStyleSheet(style::ParseCSS(
                "div {font-family:RequestedFont;font-size:16px}",
            ));
            crate::page::lifecycle::style_step::ResolveLayoutStyles(&mut document, &constraints);
            let mut layout =
                layout::LayoutEngine::new(&crate::CreateLayoutRegistry());
            LayoutWithSystemFonts(
                &mut layout,
                &mut document,
                &dom::UserInteractionState::default(),
                &mut constraints,
                &mut fonts,
            );
            assert!(calls
                .borrow()
                .iter()
                .any(|q| matches!(q, SystemFontQuery::OpenFace { .. })));
            assert!(constraints
                .fonts
                .iter()
                .any(|f| f.family == "RequestedFont" && !f.bytes.is_empty()));
            {
                let _document_lease =
                    layout::lifecycle::DocumentLease::new(document.GetDocument());
                let final_result = layout
                    .GetLayoutResult()
                    .expect("only settled layout returned");
                fn selected(node: layout::result::PaintFragmentCursor<'_>) -> bool {
                    node.PaintGlyphRuns()
                        .is_some_and(|runs| runs.iter().any(|run| run.font_face_index > 0))
                        || node.Children().any(selected)
                }
                assert!(
                    selected(final_result.PaintCursor()),
                    "final glyphs select admitted exact face, not emergency .notdef"
                );
            }
            let before = calls.borrow().len();
            LayoutWithSystemFonts(
                &mut layout,
                &mut document,
                &dom::UserInteractionState::default(),
                &mut constraints,
                &mut fonts,
            );
            assert_eq!(before, calls.borrow().len(), "stable pass is terminal");
        });
    }
}
