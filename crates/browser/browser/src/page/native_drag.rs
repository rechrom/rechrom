//! RenderWidget drag-source completion assembly. The source EventHandler owns
//! dragend, touch cleanup and DataTransfer policy; Page lends its live runtime.
use super::*;
use interaction::{
    mutation::DragOperation,
    input_events::web::{Type, WebMouseEvent, Button, PointF},
};
impl Page {
    /// WebFrameWidgetImpl::DragSourceEndedAt (cc:752-780): completion belongs to
    /// this Page and pointer, even if another tab becomes active meanwhile.
    pub fn EndSystemDrag(
        &mut self,
        pointer_id: i32,
        position: Option<(f32, f32)>,
        screen_position: Option<(f32, f32)>,
        completed_at: std::time::Instant,
        operation: DragOperation,
    ) -> io::Result<()> {
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        self.Lifecycle().Input()?.FlushFrameInputs()?;
        self.state.UpdateStyleAndLayoutForFrame(self.state.FrameTree().root)?;
        // wl_data_source does not disclose final local/global drop coordinates.
        // Preserve the live MouseEventManager's last observed positions when
        // the native host explicitly reports those values as unavailable.
        let interaction = self.state.RootInteraction().ok_or_else(|| io::Error::other("detached drag source"))?;
        let mouse = interaction.Query();
        let position = position
            .map(|(x, y)| PointF::new(x, y))
            .unwrap_or_else(|| mouse.LastKnownMousePositionInViewport());
        let screen_position = screen_position
            .map(|(x, y)| PointF::new(x, y))
            .unwrap_or_else(|| mouse.LastKnownMouseScreenPosition());
        let mut event = WebMouseEvent::new(
            Type::kMouseMove,
            position,
            screen_position,
            Button::kLeft,
            0,
            0,
            self.state
                .CompositorClock().InputTime(completed_at),
            interaction::input_events::web::MenuSourceType::kNone,
            pointer_id,
        );
        event.SetFrameScale(1.);
        // EventHandler::DragSourceEndedAt's kRelease hit test at this point
        // updates :hover and clears :active (event_handler.cc:2480-2484,
        // document.cc:5429-5432).
        browser_tracing::instant(
            "input",
            "Page.DragSourceEndedAt",
            &[("x", f64::from(position.x())), ("y", f64::from(position.y()))],
        );
        let ended = self.RootFrameTurn(interaction::mutation::InteractionMutation::DragSourceEnded {
            event: &event,
            operation,
        });
        // DragSourceEndedAt's ScopedClosureRunner runs DragSourceSystemDragEnded
        // (web_frame_widget_impl.cc:757-759, 782-792): the widget stops
        // ignoring input even when the source turn failed.
        self.state.widget.SetDoingDragAndDrop(false);
        ended?;
        self.Lifecycle().UpdateFrameAndStartVisibleDeferredImages()?;
        self.Lifecycle().UpdateCursor();
        Ok(())
    }
}

impl Page {
    /// Renderer target entry for native or DevTools hosts. The action travels
    /// through this Page's ordinary script task scope, so drag listeners and
    /// synchronous default actions borrow its current runtime and live owners.
    pub fn HandleTargetDrag(
        &mut self,
        event: WebMouseEvent,
        action: interaction::mutation::DragTargetAction,
    ) -> io::Result<interaction::mutation::DragTargetOperation> {
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        self.Lifecycle().Input()?.FlushFrameInputs()?;
        self.state.UpdateStyleAndLayoutForFrame(self.state.FrameTree().root)?;
        self.EnsureInteractionScrollOwners();
        let result = {
            let result = Cell::new(None);
            self.RootFrameTurn(interaction::mutation::InteractionMutation::DragTarget {
                event: &event,
                action: &action,
                result: &result,
            })?;
            result
                .take()
                .ok_or_else(|| io::Error::other("drag target did not complete"))?
        };
        self.Lifecycle().UpdateFrameAndStartVisibleDeferredImages()?;
        self.Lifecycle().UpdateCursor();
        Ok(result)
    }
}

impl Page {
    pub fn TargetSystemDrag(
        &mut self,
        action: interaction::mutation::DragTargetAction,
        position: (f32, f32),
        screen: Option<(f32, f32)>,
        modifiers: i32,
        observed_at: std::time::Instant,
    ) -> io::Result<interaction::mutation::DragTargetOperation> {
        let point = PointF::new(position.0, position.1);
        let screen = match screen {
            Some((x, y)) => PointF::new(x, y),
            None => self.Lifecycle().Input()?.Interaction().Query().LastKnownMouseScreenPosition(),
        };
        let mut event = WebMouseEvent::new(
            Type::kMouseMove,
            point,
            screen,
            Button::kLeft,
            0,
            modifiers,
            self.state
                .CompositorClock().InputTime(observed_at),
            interaction::input_events::web::MenuSourceType::kNone,
            0,
        );
        event.SetFrameScale(1.);
        self.HandleTargetDrag(event, action)
    }
}

impl Page {
    /// FileInputType::FilesChosen for a webkitdirectory drop
    /// (file_input_type.cc): the enumeration ChromeClient started for a file
    /// input of any frame of this Page returns to that frame's Document,
    /// while it is still the Document and the request the latest for its
    /// input.
    pub(super) fn DirectoryFilesChosen(&mut self, result: DirectoryEnumerationResult) -> io::Result<()> {
        let request = result.request;
        let domain = self.state.FrameTree().clone();
        // The frame whose current Document started the enumeration.
        let target = std::iter::once((domain.root, domain.FrameDocument(domain.root)))
            .chain(domain.frames.borrow().values().map(|frame| {
                (frame.state.Identity(), frame.runtime.borrow().clone())
            }))
            .find_map(|(token, doc)| {
                let doc = doc?;
                let identity = doc.engines.document.borrow().GetDocument().RootHandle().Identity();
                (identity == request.document_identity).then_some((token, doc))
            });
        let Some((token, doc)) = target else {
            return Ok(());
        };
        let current = doc
            .directory_drop_requests
            .borrow()
            .get(&request.target)
            .copied();
        if current != Some(request.request_id) {
            return Ok(());
        }
        doc.directory_drop_requests
            .borrow_mut()
            .remove(&request.target);
        if token != domain.root {
            // The child frame's turn, with its Window's listeners in scope.
            self.state
                .WithFrameTurn(token, |engine, document, script| {
                    engine.ApplyInTurn(
                        token,
                        interaction::mutation::InteractionMutation::DirectoryFilesChosen {
                            node: request.target,
                            files: result.files,
                        },
                        interaction::mutation::TurnScope::Document(document).WithScript(script),
                    )
                })
                .transpose()
                .map_err(|error| io::Error::other(error.to_string()))?;
        } else {
            self.RootFrameTurn(interaction::mutation::InteractionMutation::DirectoryFilesChosen {
                node: request.target,
                files: result.files,
            })?;
        }
        self.Lifecycle().UpdateFrameAndStartVisibleDeferredImages()
    }
}
