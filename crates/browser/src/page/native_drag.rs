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
        self.FlushFrameInputs()?;
        self.state.EnsureLayoutOutput();
        // wl_data_source does not disclose final local/global drop coordinates.
        // Preserve the live MouseEventManager's last observed positions when
        // the native host explicitly reports those values as unavailable.
        let mouse = &self.interaction.SourceInputOwners().mouse;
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
        if let Some(scripts) = &mut self.scripts {
            scripts.RunInteractionTask(popup_tasks::PageInteractionTask::SystemDragEnd {
                event: Arc::new(event),
                operation,
            })?;
        } else {
            self.interaction
                .Apply(
                    interaction::mutation::InteractionMutation::DragSourceEnded {
                        event: &event,
                        operation,
                    },
                    interaction::mutation::TurnScope::Document(&self.state.MainDocument().document.Handle()),
                )
                .map_err(|error| io::Error::other(error.to_string()))?;
        }
        self.UpdateFrameAndStartVisibleDeferredImages()?;
        self.UpdateCursor();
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
        self.FlushFrameInputs()?;
        self.state.EnsureLayoutOutput();
        self.EnsureInteractionScrollOwners();
        let result = if let Some(scripts) = &mut self.scripts {
            let result = Rc::new(Cell::new(None));
            scripts.RunInteractionTask(popup_tasks::PageInteractionTask::SystemDragTarget {
                event: Arc::new(event),
                action,
                result: result.clone(),
            })?;
            result
                .take()
                .ok_or_else(|| io::Error::other("drag target task did not complete"))?
        } else {
            let result = Cell::new(None);
            self.interaction
                .Apply(
                    interaction::mutation::InteractionMutation::DragTarget {
                        event: &event,
                        action: &action,
                        result: &result,
                    },
                    interaction::mutation::TurnScope::Document(&self.state.MainDocument().document.Handle()),
                )
                .map_err(|error| io::Error::other(error.to_string()))?;
            result
                .take()
                .ok_or_else(|| io::Error::other("drag target did not complete"))?
        };
        self.UpdateFrameAndStartVisibleDeferredImages()?;
        self.UpdateCursor();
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
        let screen = screen.map(|p| PointF::new(p.0, p.1)).unwrap_or_else(|| {
            self.interaction
                .SourceInputOwners()
                .mouse
                .LastKnownMouseScreenPosition()
        });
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
    pub fn DirectoryFilesChosen(&mut self, result: DirectoryEnumerationResult) -> io::Result<()> {
        let request = result.request;
        let domain = self.state.FrameTree().clone();
        // The frame whose current Document started the enumeration.
        let target = std::iter::once((domain.root, domain.FrameDocument(domain.root)))
            .chain(domain.frames.borrow().values().map(|frame| {
                (frame.state.Identity(), frame.runtime.borrow().clone())
            }))
            .find_map(|(token, doc)| {
                let doc = doc?;
                let identity = doc.document.borrow().GetDocument().RootHandle().Identity();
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
            domain
                .WithInputListeners(token, |engine, document| {
                    engine.Apply(
                        interaction::mutation::InteractionMutation::DirectoryFilesChosen {
                            node: request.target,
                            files: result.files,
                        },
                        interaction::mutation::TurnScope::Document(document),
                    )
                })
                .transpose()
                .map_err(|error| io::Error::other(error.to_string()))?;
        } else if let Some(scripts) = &mut self.scripts {
            scripts.RunInteractionTask(popup_tasks::PageInteractionTask::DirectoryFilesChosen {
                target: request.target,
                files: result.files,
            })?;
        } else {
            self.interaction
                .Apply(
                    interaction::mutation::InteractionMutation::DirectoryFilesChosen {
                        node: request.target,
                        files: result.files,
                    },
                    interaction::mutation::TurnScope::Document(&doc.document.Handle()),
                )
                .map_err(|error| io::Error::other(error.to_string()))?;
        }
        self.UpdateFrameAndStartVisibleDeferredImages()
    }
}
