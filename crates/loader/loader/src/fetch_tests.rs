//! Cross-package checks for the default decoder installed in a fetch context.
use crate::fetch::{decode::*, ResourceFetchContext};
use image_codec::{DecodedImage, ImageDecodeInput, ImageDecoder};
use image_resource::{
    ContainerKey, CreatedDocumentImage, DocumentImage, DocumentImageDecoder, DocumentImageEffect,
    DocumentImageFrame, DocumentImageMutation, ImageId, IntrinsicSize, MutationCause,
};
use std::{cell::RefCell, io, rc::Rc, sync::Arc, time::Instant};

struct Bitmap;
impl ImageDecoder for Bitmap {
    fn Decode(&mut self, _: &ImageDecodeInput<'_>) -> io::Result<DecodedImage> {
        unreachable!("document image decoder accepts the fixture")
    }
}

struct AnimatedDocumentImage {
    id: ImageId,
}
impl DocumentImage for AnimatedDocumentImage {
    fn apply_mutation(
        &mut self,
        mutation: DocumentImageMutation,
    ) -> io::Result<Vec<DocumentImageEffect>> {
        let DocumentImageMutation::AdvanceTimeline {
            begin_frame_sequence,
            ..
        } = mutation
        else {
            return Ok(Vec::new());
        };
        Ok(vec![
            DocumentImageEffect::FrameChanged {
                frame: Arc::new(DocumentImageFrame {
                    animation_info: image_resource::PaintImageAnimationInfo::confirmed_static(),
                    completion_state: image_resource::PaintImageCompletionState::Done,
                    resource_id: self.id,
                    revision: 2,
                    intrinsic_size: IntrinsicSize {
                        width: 10,
                        height: 20,
                    },
                    natural_sizing: None,
                    container_key: ContainerKey::new(10, 20, 1.0, 1.0),
                    record: Arc::new(()),
                }),
                cause: MutationCause {
                    begin_frame_sequence,
                },
            },
            DocumentImageEffect::RequestBeginFrame,
        ])
    }

    fn has_active_animation(&self) -> bool {
        true
    }
}

struct DocumentDecoder(std::cell::Cell<usize>);
impl DocumentImageDecoder for DocumentDecoder {
    fn can_decode(&self, _: &[u8], _: &str) -> bool {
        self.0.set(self.0.get() + 1);
        true
    }

    fn create(
        &mut self,
        resource_id: ImageId,
        _: &[u8],
        _: &str,
        container: &ContainerKey,
    ) -> io::Result<image_resource::CreatedDocumentImage> {
        Ok(CreatedDocumentImage {
            initial_frame: Arc::new(DocumentImageFrame {
                animation_info: image_resource::PaintImageAnimationInfo::confirmed_static(),
                completion_state: image_resource::PaintImageCompletionState::Done,
                resource_id,
                revision: 1,
                intrinsic_size: IntrinsicSize {
                    width: 10,
                    height: 20,
                },
                natural_sizing: None,
                container_key: container.clone(),
                record: Arc::new(()),
            }),
            image: Box::new(AnimatedDocumentImage { id: resource_id }),
            effects: vec![DocumentImageEffect::RequestBeginFrame],
        })
    }
}

fn context(engine: Rc<dyn IDecodeEngine>) -> ResourceFetchContext {
    ResourceFetchContext::new(
        Rc::new(RefCell::new(
            transport::DefaultURLLoader::new(Default::default()).unwrap(),
        )),
        engine,
        "https://example.test/".into(),
        Default::default(),
    )
}

#[test]
fn font_jobs_and_binary_faces_share_the_injected_decoder_and_validation() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Decoder(AtomicUsize);
    impl IWebFontEngine for Decoder {
        fn Decode(&self, bytes: Vec<u8>) -> io::Result<Vec<u8>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(bytes)
        }
    }
    let decoder = Arc::new(Decoder(AtomicUsize::new(0)));
    let engine = DecodeEngine::new(DecodeServices {
        web_fonts: Some(decoder.clone()),
        ..Default::default()
    });
    let context = context(Rc::new(engine));
    let invalid = b"bad font".to_vec();
    let error = context.DecodeFont(invalid.clone()).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    let mut job = context.BeginFontDecode(invalid.clone()).unwrap();
    assert_eq!(job.poll().unwrap().unwrap_err().kind(), error.kind());
    context.Detach();
    assert!(context.DecodeFont(invalid.clone()).is_err());
    assert!(context.BeginFontDecode(invalid).is_err());
    assert_eq!(decoder.0.load(Ordering::Relaxed), 2);
}

#[test]
fn routes_separate_decoders_and_retains_document_timeline() {
    let selected = Rc::new(RefCell::new(DocumentDecoder(Default::default())));
    let mut engine = DecodeEngine::new(DecodeParts {
        documents: Box::new(DocumentImageEngine::new(Some(selected.clone()))),
        ..DecodeParts::from(DecodeServices::default())
    });
    engine.BindServices(DecodeServices {
        bitmap_decoder: Some(Rc::new(RefCell::new(Bitmap))),
        document_image_decoder: Some(Rc::new(RefCell::new(DocumentDecoder(Default::default())))),
        ..Default::default()
    });
    let engine = Rc::new(engine);
    let context = context(engine.clone());
    let sibling = context.ForDocument("https://example.test/child".into());
    assert!(context.DecodeFont(b"not a font".to_vec()).is_err());
    context.ObserveImageId(6);
    let mut job = context
        .BeginImageDecode(
            b"<svg/>".to_vec().into(),
            "image/svg+xml",
            &ContainerKey::new(10, 20, 1.0, 1.0),
        )
        .unwrap();
    assert_eq!(selected.borrow().0.get(), 1);
    assert!(context.HasDocumentImage(7));
    assert!(matches!(
        job.poll(),
        Some(Ok(DecodedImageResource::Document { resource_id: 7, .. }))
    ));
    assert!(context.HasAnimatedImages());
    assert!(!sibling.HasAnimatedImages());
    assert!(sibling
        .MutateDocumentImage(DecodeMutation::SetPreferredColorScheme {
            resource_id: 7,
            scheme: 1,
        })
        .is_err());
    sibling.ReleaseDocumentImage(7);
    assert!(sibling
        .AdvanceDocumentImages(Instant::now(), 41)
        .unwrap()
        .is_empty());
    // Both contexts now have a pending image. The empty-context fast path
    // cannot mask an unscoped Update on the shared decoder.
    let child = sibling
        .DecodeImage(
            b"<svg/>".to_vec().into(),
            "image/svg+xml",
            &ContainerKey::new(10, 20, 1.0, 1.0),
        )
        .unwrap();
    assert!(matches!(
        child,
        DecodedImageResource::Document { resource_id: 8, .. }
    ));
    assert!(sibling.HasAnimatedImages());
    let effects = context.AdvanceDocumentImages(Instant::now(), 42).unwrap();
    assert!(matches!(
        effects.as_slice(),
        [
            DecodeEffect::DocumentImageFrameChanged { frame },
            DecodeEffect::RequestBeginFrame { resource_id: 7 },
        ] if frame.resource_id == 7 && frame.revision == 2
    ));
    assert!(context.HasAnimatedImages());
    // This fixture stops requesting frames on a container change.
    let effects = context
        .MutateDocumentImage(DecodeMutation::SetContainer {
            resource_id: 7,
            container: ContainerKey::new(20, 40, 1.0, 1.0),
        })
        .unwrap();
    assert!(effects.is_empty());
    assert!(!context.HasAnimatedImages());
    assert!(sibling.HasAnimatedImages());
    drop(context);
    assert!(sibling.HasDocumentImage(8));
    assert!(!engine.Query().HasDocumentImage(7));
    assert!(!engine.Query().HasPendingBeginFrameFor(&|id| id == 7));
}
