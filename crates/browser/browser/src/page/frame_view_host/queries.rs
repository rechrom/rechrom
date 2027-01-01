//! Read only the current frame's requested facts. Selection queries need
//! neither the Page's paint state nor a new lifecycle pass.
use super::{FrameDocument, FrameViewHost, FrameViewScope, InteractionFrameId, LocalFrame};
use interaction::embedder::{
    editing::{
        CaretBoundsForSelectionForFocus, CommandQueryError, CreateVisibleDOMSelectionForFocus,
        DragCaretForSelection, FrameCaretForSelection, ISelectionCommandQuery, QueryCaretPosition,
        QueryPositionForPoint, RevealExtentOption, VisibleDOMSelectionRootEditableElementForFocus,
        WithEditingPositionQuery, WithSelectionCommandQuery,
    },
    focus::QueryGridFocusgroup,
    frame::{
        CaretQuery, FocusQuery, HitPositionSource, IFrameQueryProvider, ISelectionTextQuery,
        QueryRequest, SelectionQuery,
    },
};
use layout::{
    lifecycle::ILayoutEngine,
    queries::LayoutQueryRequest,
    result::FragmentKind,
    values::{DOMSelection, SelectionState, TextCaret},
};

impl FrameDocument {
    /// Keep the DOM lease and deferred Layout collection inside the call.
    /// A busy owner declines the operation, including anchor suppression.
    fn WithResidentLayout<T>(&self, read: impl FnOnce(&dyn ILayoutEngine) -> T) -> Option<T> {
        let _lease = super::super::LeaseLayoutDocument(&self.engines.document)?;
        let _heap = FrameViewHost::EnterLayoutHeap();
        let layout = self.Layout().try_borrow().ok()?;
        Some(read(&*layout))
    }

    /// Only the original active document can interpret frame-local node IDs.
    fn WithBoundDocument<T>(
        &self,
        root: dom::Node,
        read: impl FnOnce(&dom::Document) -> T,
    ) -> Option<T> {
        let owner = self.engines.document.Cell().try_borrow().ok()?;
        let document = owner.GetDocument();
        if !document.IsActive() || document.RootHandle() != root {
            return None;
        }
        Some(read(document))
    }

    pub(super) fn WithBoundLayout<T>(
        &self,
        root: dom::Node,
        read: impl FnOnce(&dom::Document, &dyn ILayoutEngine) -> T,
    ) -> Option<T> {
        self.WithBoundDocument(root, |document| {
            self.WithResidentLayout(|layout| read(document, layout))
        })?
    }

    /// No lifecycle or mutation while a focus or selection query is open.
    fn WithDocumentQuery(
        &self,
        local: &LocalFrame,
        root: dom::Node,
        read: impl FnOnce(&FrameLayoutQuery<'_>),
    ) {
        self.WithBoundLayout(root, |document, layout| {
            let _scope = FrameViewScope::Enter();
            read(&FrameLayoutQuery {
                local,
                document,
                layout,
                selections: &self.editing.selections,
            });
        });
    }

    fn ActiveDocumentRoot(&self) -> Option<dom::Node> {
        let owner = self.engines.document.Cell().try_borrow().ok()?;
        let document = owner.GetDocument();
        document.IsActive().then(|| document.RootHandle())
    }
}

impl IFrameQueryProvider for FrameViewHost {
    fn Query(&self, frame: InteractionFrameId, request: QueryRequest<'_>) {
        let Ok((_, local, doc)) = self.Owners(frame) else {
            return;
        };
        match request {
            QueryRequest::ActiveDocument { result } => {
                if let Some(root) = doc.ActiveDocumentRoot() {
                    *result = Some(root);
                }
            }
            QueryRequest::IsPageFocused { document, result } => {
                if doc.ActiveDocumentRoot() == Some(document) {
                    *result = local.Page().is_some_and(|page| page.IsPageFocused());
                }
            }
            QueryRequest::HasLayoutView { document, result } => {
                doc.WithDocumentQuery(&local, document, |query| {
                    *result = query.layout.Query().Output().is_some();
                });
            }
            QueryRequest::HasLayoutObject {
                document,
                node,
                result,
            } => {
                doc.WithDocumentQuery(&local, document, |query| {
                    *result = query.HasLayoutObject(node);
                });
            }
            QueryRequest::Focus { document, query } => match query {
                FocusQuery::Facts { node, result } => {
                    doc.WithDocumentQuery(&local, document, |frame| {
                        let layout = frame.layout.Query();
                        layout.Query(LayoutQueryRequest::Focus {
                            node: node.0,
                            result,
                        });
                    });
                }
                FocusQuery::ReadingFlowNodes { node, result } => {
                    doc.WithDocumentQuery(&local, document, |frame| {
                        let layout = frame.layout.Query();
                        layout.Query(LayoutQueryRequest::ReadingFlowNodes {
                            node: node.0,
                            result,
                        });
                    });
                }
                FocusQuery::Grid {
                    root,
                    query,
                    result,
                } => {
                    doc.WithDocumentQuery(&local, document, |frame| {
                        *result = frame.layout.Query().Output().and_then(|output| {
                            QueryGridFocusgroup(frame.document, output, root.0, query)
                        });
                    });
                }
                FocusQuery::ReadingOrder { items } => {
                    // Element::ReadingFlowChildren (element.cc:877-939).
                    // Computed style belongs to the element, even if it
                    // has no box. No layout or paint borrow for this batch.
                    doc.WithBoundDocument(document, |document| {
                        for item in items {
                            item.order = reading_order(document, item.node.0);
                        }
                    });
                }
            },
            QueryRequest::Selection { document, query } => {
                doc.WithDocumentQuery(&local, document, |frame| frame.Selection(query));
            }
        }
    }
}

fn reading_order(document: &dom::Document, id: u64) -> Option<i32> {
    let index = document.FindNodeById(id)?;
    if document.Node(index).Type() != dom::DOMNodeType::kElement
        || document.PseudoElementFacts(index).is_some()
    {
        return None;
    }
    Some(
        document
            .ResolvedStyleFor(index)
            .and_then(|style| style.ComputedStyle())
            .map_or(0, |style| style.ReadingOrder()),
    )
}

struct FrameLayoutQuery<'a> {
    local: &'a LocalFrame,
    document: &'a dom::Document,
    layout: &'a dyn ILayoutEngine,
    selections: &'a SelectionState,
}

impl FrameLayoutQuery<'_> {
    fn HasLayoutObject(&self, node: u64) -> bool {
        self.layout
            .EventRegistry()
            .EventRegistryLayout(Some(node))
            .is_some()
    }

    fn Selection(&self, query: SelectionQuery<'_>) {
        match query {
            SelectionQuery::HitPosition {
                node,
                source,
                locale,
                result,
            } => {
                let Some(index) = node.Index(self.document) else {
                    return;
                };
                if self.document.NodeDocumentHandle(index) != self.document.RootHandle() {
                    return;
                }
                let Some(output) = self.layout.Query().Output() else {
                    return;
                };
                *result = match source {
                    HitPositionSource::Point {
                        point,
                        move_to_horizontal_boundary,
                    } => {
                        let options = layout::values::EditingPositionOptions {
                            move_caret_to_horizontal_boundary_when_past_top_or_bottom:
                                move_to_horizontal_boundary,
                            ..Default::default()
                        };
                        QueryPositionForPoint(self.document, output, node, &point, options, locale)
                    }
                    HitPositionSource::Caret(query) => {
                        QueryCaretPosition(self.document, output, node, query, locale)
                    }
                };
            }
            SelectionQuery::Caret { query, result } => *result = self.Caret(query),
            SelectionQuery::Visible {
                selection,
                result,
                editable_caret,
            } => {
                *result = self.VisibleSelection(selection.copied());
                if let Some(editable) = editable_caret {
                    *editable = result.is_some_and(|visible| {
                        visible.anchor == visible.focus
                            && visible
                                .anchor
                                .node_id
                                .is_some_and(|node| self.IsEditable(node))
                    });
                }
            }
            SelectionQuery::RootEditableElement { selection, result } => {
                *result = self.RootEditableElement(selection.copied());
            }
            SelectionQuery::TextOverflowOwner { node, result } => {
                *result = self
                    .layout
                    .Selection()
                    .SelectionTextOverflowOwnerIdentity(node);
            }
            SelectionQuery::AbsoluteBounds { result } => {
                *result = Some(self.layout.Query().AbsoluteLayoutSelectionBounds());
            }
            SelectionQuery::CaretBounds {
                selection,
                extent,
                result,
            } => {
                *result = self.CaretBounds(selection.copied(), extent);
            }
            SelectionQuery::Text { read } => read(self),
            SelectionQuery::Positions { read } => {
                if let Some(output) = self.layout.Query().Output() {
                    WithEditingPositionQuery(self.document, output, read);
                }
            }
            SelectionQuery::CommandPositions { read, status } => {
                *status = self.WithCommandPositions(read);
            }
        }
    }

    fn WithCommandPositions(
        &self,
        read: &mut dyn FnMut(&dyn ISelectionCommandQuery),
    ) -> Result<(), CommandQueryError> {
        let page = self
            .local
            .Page()
            .ok_or(CommandQueryError::MissingTextSettings)?;
        let settings = page
            .settings
            .interaction_text_settings
            .try_borrow()
            .map_err(|_| CommandQueryError::MissingTextSettings)?;
        let settings = settings
            .as_ref()
            .ok_or(CommandQueryError::MissingTextSettings)?;
        let output = self
            .layout
            .Query()
            .Output()
            .ok_or(CommandQueryError::MissingLayout)?;
        WithSelectionCommandQuery(self.document, output, settings, read);
        Ok(())
    }

    fn IsEditable(&self, node: u64) -> bool {
        dom_values::editable::IsEditable(
            &dom::persistent_document::DOMEditableFacts(self.document),
            node,
            Default::default(),
        )
    }

    fn Caret(&self, query: &CaretQuery) -> Option<TextCaret> {
        let output = self.layout.Query().Output()?;
        match query {
            CaretQuery::Insertion { focused } => {
                let focused = (*focused)?;
                focused.AsNode().Index(self.document)?;
                FrameCaretForSelection(self.document, output, self.selections, Some(focused.Id()))
            }
            CaretQuery::Drag(selection) => {
                DragCaretForSelection(self.document, output, Some(*selection))
            }
        }
    }

    fn VisibleSelection(&self, selection: Option<DOMSelection>) -> Option<DOMSelection> {
        CreateVisibleDOMSelectionForFocus(self.document, self.layout.Query().Output()?, selection)
    }

    fn RootEditableElement(&self, selection: Option<DOMSelection>) -> Option<u64> {
        VisibleDOMSelectionRootEditableElementForFocus(
            self.document,
            self.layout.Query().Output()?,
            selection,
        )
    }

    fn CaretBounds(
        &self,
        selection: Option<DOMSelection>,
        extent: RevealExtentOption,
    ) -> Option<gfx::Rect> {
        let query = self.layout.Query();
        let width = foundation::LayoutUnit::from_f64(query.DevicePixelRatio().max(1.0));
        Some(CaretBoundsForSelectionForFocus(
            self.document,
            query.Output()?,
            selection,
            extent,
            width.ToDouble(),
        ))
    }
}

impl ISelectionTextQuery for FrameLayoutQuery<'_> {
    fn VisitText(&self, visit: &mut dyn FnMut(u64, u64)) -> bool {
        // LayoutSelection::Commit (layout_selection.cc:287-337). An edit
        // can invalidate the paint input before the next rendering turn.
        let Some(tree) = self.layout.Fragments() else {
            return false;
        };
        let Some(ids) = tree.Ids() else {
            return false;
        };
        for id in ids {
            let Some(fragment) = tree.Query(id) else {
                return false;
            };
            if matches!(
                fragment.Kind(),
                FragmentKind::kText | FragmentKind::kGeneratedText
            ) {
                let node = fragment.NodeId();
                if node != 0 {
                    visit(node, fragment.LogicalTreeOrder());
                }
            }
        }
        true
    }
}
