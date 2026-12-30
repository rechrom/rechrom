//! Page implementations at the LayoutResult and PaintArtifact boundaries.
use super::super::*;
use super::PageLifecycle;

/// LayoutEngine owns its resident tree. Only a new Document asks for
/// another instance, leaving the source tree intact during a commit.
#[allow(private_bounds)]
pub trait PageLayout: FrameLayout {
    fn for_document(&self, allocator: crate::MemoryAllocator) -> Rc<dyn PageLayout>;
}

impl<T: layout::lifecycle::ILayoutEngine> PageLayout for RefCell<T> {
    fn for_document(&self, allocator: crate::MemoryAllocator) -> Rc<dyn PageLayout> {
        Rc::new(RefCell::new(self.borrow().for_document(allocator)))
    }
}

/// The same local-root backend records across commits.
#[allow(private_bounds)]
pub trait PagePaint: FramePaint {
    fn document_images(
        &self,
        host: &crate::PageHostEnvironment,
    ) -> Option<Rc<RefCell<dyn DocumentImageDecoder>>> {
        crate::document_image_decoder(foundation::SVG_DOCUMENTS, host)
    }
}

impl<T: paint::queries::IPaintEngine> PagePaint for RefCell<T> {}

pub(in crate::page) trait FramePaint {
    fn paint(&self) -> &RefCell<dyn paint::queries::IPaintEngine>;
    fn configure_decode(&self, decode: &mut loader::fetch::decode::DecodeEngine);
    fn ApplyPaint(&self, mutation: paint::PaintMutation) -> foundation::LifecycleInvalidation;
    fn ResetForDocument(&self);
    fn UpdateFrame(&self, cycle: &mut PageLifecycle<'_>, discover_images: bool) -> io::Result<()>;
}

impl<T: paint::queries::IPaintEngine> FramePaint for RefCell<T> {
    fn paint(&self) -> &RefCell<dyn paint::queries::IPaintEngine> {
        self
    }
    fn configure_decode(&self, decode: &mut loader::fetch::decode::DecodeEngine) {
        decode.SetImageBitmapRasterizer(Rc::new(
            crate::image_bitmap_service::RasterImageBitmapService,
        ));
    }
    fn ApplyPaint(&self, mutation: paint::PaintMutation) -> foundation::LifecycleInvalidation {
        self.borrow_mut().Apply(mutation)
    }
    fn ResetForDocument(&self) {
        self.borrow_mut().ResetForDocument();
    }
    fn UpdateFrame(&self, cycle: &mut PageLifecycle<'_>, discover_images: bool) -> io::Result<()> {
        cycle.RunRenderingLifecycle()?;
        if discover_images {
            let _trace = browser_tracing::span("lifecycle", "Page.StartVisibleDeferredImages");
            cycle.StartVisibleDeferredImages()?;
        }
        Ok(())
    }
}

pub(in crate::page) fn NoRendering() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "Page has no compositor")
}

impl Page {
    pub fn HasLayout(&self) -> bool {
        self.MainDocument().layout.is_some()
    }
    pub fn HasPaint(&self) -> bool {
        self.state.paint.is_some()
    }
    pub fn HasRendering(&self) -> bool {
        self.state.widget.HasCompositor()
    }

    /// Stop at LayoutClean. Layout publishes geometry for Query().Output().
    /// Paint also publishes fragments for GetLayoutResult(), without running PaintEngine.
    pub fn UpdateLayout(&mut self, purpose: LayoutUpdateKind) -> io::Result<()> {
        if !self.HasLayout() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "Page has no layout engine",
            ));
        }
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        self.state.UpdateStyleAndLayoutRecursive(purpose)
    }
}

impl PageState {
    pub(in crate::page) fn PaintEngine(&self) -> &RefCell<dyn paint::queries::IPaintEngine> {
        self.paint
            .as_ref()
            .expect("paint requires a PaintEngine")
            .paint()
    }
}

/// A Document can outlive its Page. Keep its detach and environment updates
/// with its own layout instance, independent of the current local root.
pub(in crate::page) trait FrameLayout {
    fn run_tasks(&self, page: &PageState);
    fn update(&self, page: &PageState, token: u64) -> io::Result<()>;
    fn layout(&self) -> &RefCell<dyn layout::lifecycle::ILayoutEngine>;
    fn Apply(
        &self,
        owner: &DOM,
        mutation: layout::mutation::LayoutMutation<'_>,
    ) -> foundation::LifecycleInvalidation;
    fn Detach(&self, owner: &DOM);
    fn ConnectImages(&self, doc: &Rc<FrameDocument>, resources: &DocumentResourceFetcher);
}

impl<T: layout::lifecycle::ILayoutEngine> FrameLayout for RefCell<T> {
    fn run_tasks(&self, page: &PageState) {
        page.RunTextOverflowLayoutInvalidationTasks()
    }
    fn update(&self, page: &PageState, token: u64) -> io::Result<()> {
        page.RunLayoutForFrame(token)
    }
    fn layout(&self) -> &RefCell<dyn layout::lifecycle::ILayoutEngine> {
        self
    }
    fn Apply(
        &self,
        owner: &DOM,
        mutation: layout::mutation::LayoutMutation<'_>,
    ) -> foundation::LifecycleInvalidation {
        self.borrow_mut().Apply(owner.GetDocument(), mutation)
    }
    fn Detach(&self, owner: &DOM) {
        dom::DOMLayoutMutations::DetachLayoutTreeFromEngine(owner, &mut *self.borrow_mut());
    }
    fn ConnectImages(&self, doc: &Rc<FrameDocument>, resources: &DocumentResourceFetcher) {
        doc.ConnectLayoutImages(resources);
    }
}
