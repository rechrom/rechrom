use super::*;

impl FrameHost for RoutedClients {
    fn QueryProvider(&self) -> Option<&dyn interaction_hit_testing::frame::IFrameQueryProvider> {
        self.host.QueryProvider()
    }

    fn Root(&self) -> u64 {
        self.host.Root()
    }
    fn Parent(&self, frame: u64) -> Option<u64> {
        self.host.Parent(frame)
    }
    fn Children(&self, frame: u64) -> Vec<u64> {
        self.host.Children(frame)
    }
    fn FrameOfNode(&self, node: &dom::Node) -> Option<u64> {
        self.host.FrameOfNode(node)
    }
    fn OwnerElement(&self, frame: u64) -> Option<dom::Node> {
        self.host.OwnerElement(frame)
    }
    fn ContentFrame(&self, parent: u64, owner: &dom::Node) -> FrameRef {
        self.host.ContentFrame(parent, owner)
    }
    fn Generation(&self, frame: u64) -> Option<u64> {
        self.host.Generation(frame)
    }
    fn WithFrame(
        &self,
        frame: u64,
        read: &mut dyn FnMut(&FrameView<'_>),
    ) -> Result<(), FrameViewError> {
        self.host.WithFrame(frame, read)
    }
    fn WithFrameView(
        &self,
        frame: u64,
        read: &mut dyn FnMut(&FrameView<'_>),
    ) -> Result<(), FrameViewError> {
        self.host.WithFrameView(frame, read)
    }
    fn WithLayout(
        &self,
        frame: u64,
        read: &mut dyn FnMut(&InteractionDocument, &dyn layout::lifecycle::ILayoutEngine),
    ) -> Result<(), FrameViewError> {
        self.host.WithLayout(frame, read)
    }
    fn UpdateLifecycle(&self, frame: u64, target: LifecycleTarget) -> Result<(), FrameViewError> {
        self.host.UpdateLifecycle(frame, target)
    }
    fn Apply(&self, frame: u64, mutation: FrameMutation<'_>) {
        interaction_hit_testing::frame::AssertNoFrameViewOpen("FrameHost::Apply");
        if let Some(slot) = self.output.upgrade() {
            slot.Emit(OutputMutation::Frame {
                frame,
                mutation: InteractionOutput::FrameMutation(mutation),
            });
        }
    }
    fn QueryScroll(&self, frame: u64, query: ScrollQuery<'_>) {
        self.host.QueryScroll(frame, query)
    }
    fn ScrollAnimationTimeline(&self, element: foundation::CompositorElementId) -> Option<i32> {
        self.host.ScrollAnimationTimeline(element)
    }
    fn ComputeEditingStyle(
        &self,
        frame: u64,
        query: EditingStyleQuery<'_>,
    ) -> Result<EditingStyleAnswer, cssom::editing_style::EditingStyleError> {
        self.host.ComputeEditingStyle(frame, query)
    }
    fn PaintDragImage(&self, frame: u64, request: DragImageRequest) -> io::Result<DragImageResult> {
        self.host.PaintDragImage(frame, request)
    }
}
