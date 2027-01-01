//! Document images stay on the owner thread. Only the requesting fetch
//! context knows which live images belong to its Document.
use crate::DecodeEffect;
use image_resource::{
    ContainerKey, DocumentImageDecoder, DocumentImageFrame, DocumentImageMutation,
    ImageBitmapProvider, ImageBitmapRasterizer, ImageId,
};
use std::{cell::RefCell, io, rc::Rc, sync::Arc, time::Instant};

pub trait IDocumentImageEngine {
    fn BindDecoder(&mut self, decoder: Rc<RefCell<dyn DocumentImageDecoder>>);
    /// None leaves the bytes for bitmap decoding. An accepted document must
    /// be installed under resource_id before its first frame is returned.
    fn TryCreate(
        &self,
        resource_id: ImageId,
        bytes: &[u8],
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<Option<Arc<DocumentImageFrame>>>;
    fn Has(&self, resource_id: ImageId) -> bool;
    fn HasPendingBeginFrameFor(&self, owned: &dyn Fn(ImageId) -> bool) -> bool;
    fn Release(&self, resource_id: ImageId);
    fn Clear(&self);
    fn Mutate(
        &self,
        resource_id: ImageId,
        mutation: DocumentImageMutation,
    ) -> io::Result<Vec<DecodeEffect>>;
    fn AdvanceTimelinesFor(
        &self,
        frame_time: Instant,
        begin_frame_sequence: u64,
        owned: &dyn Fn(ImageId) -> bool,
    ) -> io::Result<Vec<DecodeEffect>>;
    fn BitmapProvider(
        &self,
        resource_id: ImageId,
        rasterizer: Rc<dyn ImageBitmapRasterizer>,
    ) -> Rc<dyn ImageBitmapProvider>;
}
