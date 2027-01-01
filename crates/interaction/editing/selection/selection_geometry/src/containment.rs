// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/editing/frame_selection.cc:931-970.
use interaction_editing_core::core::editing::{
    editing_behavior::InteractionTextSettings,
    frame_selection_positions::{FrameSelectionPosition, SelectionPositionsError},
    local_frame_selection::PageFrameSelection,
};
use interaction_hit_testing::core::layout::hit_test_location::HitTestLocation;
use layout::values::EditingPositionWithAffinity;
use std::{cell::RefCell, cmp::Ordering, rc::Rc};

/// FrameSelection::Contains (frame_selection.cc:931-970). Resolve endpoints
/// and the point in the same frame. Only materialized positions retain owners.
pub fn ContainsPoint(
    frame: &Rc<PageFrameSelection>,
    settings: &InteractionTextSettings,
    point: foundation::PhysicalOffset,
) -> Result<bool, SelectionPositionsError> {
    use interaction_editing_core::core::editing::frame_selection::SelectionContainmentSource;
    use interaction_editing_core::core::editing::local_frame_selection::FrameSelectionValue;
    struct Source<'v> {
        frame: &'v Rc<PageFrameSelection>,
        settings: &'v InteractionTextSettings,
        error: RefCell<Option<SelectionPositionsError>>,
    }
    impl Source<'_> {
        fn Position(&self, value: EditingPositionWithAffinity) -> FrameSelectionPosition {
            FrameSelectionPosition {
                value,
                frame: self.frame.clone(),
                locale: self.settings.ui_locale.clone(),
            }
        }
    }
    impl SelectionContainmentSource<FrameSelectionValue> for Source<'_> {
        type Position = FrameSelectionPosition;
        fn HasLayoutView(&self) -> bool {
            self.frame.SelectionView().HasLayoutView()
        }
        fn ComputeVisibleSelectionInDOMTreeIsNonNull(
            &self,
            selection: &FrameSelectionValue,
        ) -> bool {
            self.frame.CreateVisibleSelection(selection.0).is_some()
        }
        fn VisibleFlatSelectionEndpoints(
            &self,
            selection: &FrameSelectionValue,
        ) -> Option<(FrameSelectionPosition, FrameSelectionPosition)> {
            let selection = selection.0?;
            let selection = self
                .frame
                .WithFlatPositions(&self.settings.ui_locale, |ctx| {
                    ctx.VisibleFlatSelection(selection)
                })??;
            let a = self.Position(EditingPositionWithAffinity {
                position: selection.anchor,
                affinity: selection.affinity,
            });
            let f = self.Position(EditingPositionWithAffinity {
                position: selection.focus,
                affinity: selection.affinity,
            });
            Some(if a.partial_cmp(&f) == Some(Ordering::Greater) {
                (f, a)
            } else {
                (a, f)
            })
        }
        fn HitTestPositionReadOnlyActive(
            &self,
            point: &foundation::PhysicalOffset,
        ) -> Option<FrameSelectionPosition> {
            use interaction_hit_testing::core::layout::hit_test_request::RequestType;
            let hit = match self.frame.SelectionView().HitTestInLocalFrame(
                HitTestLocation::FromPhysicalOffset(*point),
                RequestType::kReadOnly as u32 | RequestType::kActive as u32,
            ) {
                Ok(hit) => hit,
                Err(error) => {
                    *self.error.borrow_mut() = Some(SelectionPositionsError::HitTest(error));
                    return None;
                }
            };
            let position = hit.GetPosition()?;
            let native = position.ResolveIn(self.frame.DocumentOwner().borrow().GetDocument())?;
            Some(self.Position(native))
        }
    }
    let source = Source {
        frame,
        settings,
        error: RefCell::new(None),
    };
    let contains = frame.ContainsWithSource(&source, &point);
    let error = source.error.borrow_mut().take();
    error.map_or(Ok(contains), Err)
}
