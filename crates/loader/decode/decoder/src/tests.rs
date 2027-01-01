use super::*;
use decode_contracts::{
    BitmapDecoderFactory, DecodeServices, DecodeWakeSlot, DecodedImageResource, IDecodeEngine,
    ImageDecodeJob, ImageDecodeRequest, VideoFrameDecodeRequest,
};
use image_codec::{ImageDecodeInput, ImageDecoder};
use image_resource::ContainerKey;
use std::{cell::RefCell, io, rc::Rc, sync::Arc};

#[test]
fn static_header_publishes_in_response_task_without_a_decode_wake() {
    use image_codec::{DecodedImage, StaticImageMetadata};
    use image_resource::{ImageOrientation, IntrinsicSize, PaintImageAlphaType};

    struct HeaderDecoder;
    impl ImageDecoder for HeaderDecoder {
        fn BackgroundFactory(&self) -> Option<BitmapDecoderFactory> {
            Some(Arc::new(|| Box::new(HeaderDecoder)))
        }

        fn DecodeSize(
            &mut self,
            _: &ImageDecodeInput<'_>,
        ) -> io::Result<Option<StaticImageMetadata>> {
            Ok(Some(StaticImageMetadata {
                filename_extension: Some("jpg"),
                size: IntrinsicSize {
                    width: 32,
                    height: 16,
                },
                orientation: ImageOrientation::kDefault,
                alpha_type: PaintImageAlphaType::Unpremultiplied,
                opaque: true,
            }))
        }

        fn GetSupportedDecodeSizes(&self) -> &[IntrinsicSize] {
            &[IntrinsicSize {
                width: 16,
                height: 8,
            }]
        }

        fn Decode(&mut self, _: &ImageDecodeInput<'_>) -> io::Result<DecodedImage> {
            panic!("a header read must not request pixels")
        }
    }

    let codec = || Some(Rc::new(RefCell::new(HeaderDecoder)) as Rc<RefCell<dyn ImageDecoder>>);
    let mut late = DecodeEngine::new(DecodeServices::default());
    late.BindServices(DecodeServices {
        bitmap_decoder: codec(),
        ..Default::default()
    });
    let mut early = DecodeEngine::new(DecodeServices {
        bitmap_decoder: codec(),
        ..Default::default()
    });
    early.BindServices(DecodeServices {
        executor: Some(executor::inline()),
        ..Default::default()
    });
    for engine in [late, early] {
        let wake: DecodeWakeSlot = Default::default();
        *wake.lock().unwrap() = Some(Arc::new(|| panic!("unexpected background job")));
        let job = engine.BeginImageDecode(
            wake,
            ImageDecodeRequest {
                resource_id: 7,
                bytes: b"encoded".to_vec().into(),
                mime_type: "image/jpeg",
                container: &ContainerKey::new(0, 0, 1.0, 1.0),
            },
        );
        let ImageDecodeJob::Ready(Some(Ok(DecodedImageResource::DeferredBitmap {
            resource_id,
            decoder,
        }))) = job
        else {
            panic!("static metadata needs to be available in the response task")
        };
        assert_eq!(resource_id, 7);
        let metadata = decoder.Metadata();
        assert_eq!((metadata.size.width, metadata.size.height), (32, 16));
        assert_eq!(&**decoder.Data(), b"encoded");
        let generator = decoder.CreateGenerator(&Default::default());
        let half = IntrinsicSize {
            width: 16,
            height: 8,
        };
        assert_eq!(generator.GetSupportedDecodeSize(half), half);
    }
}

#[test]
fn video_frame_decode_job_uses_only_its_injected_provider() {
    use image_resource::{
        VideoColorMatrix, VideoColorPrimaries, VideoColorRange, VideoColorSpace, VideoFramePixels,
        VideoFrameResource, VideoPixelFormat, VideoTransferFunction,
    };
    let engine = DecodeEngine::new(DecodeServices {
        video_frame_decoder: Some(Arc::new(|bytes, _| {
            Ok(VideoFramePixels {
                rgba8: bytes.to_vec(),
                resource: VideoFrameResource {
                    width: 1,
                    height: 1,
                    orientation: Default::default(),
                    format: VideoPixelFormat::Nv12,
                    color_space: VideoColorSpace {
                        matrix: VideoColorMatrix::Bt709,
                        primaries: VideoColorPrimaries::Bt709,
                        transfer: VideoTransferFunction::Bt709Apple,
                        range: VideoColorRange::Limited,
                    },
                    y_stride: 1,
                    uv_stride: 2,
                    y_plane: Arc::new(vec![16]),
                    uv_plane: Arc::new(vec![128, 128]),
                },
            })
        })),
        ..Default::default()
    });
    let decode = |engine: &DecodeEngine, bytes: &[u8]| {
        engine
            .BeginVideoFrameDecode(
                Default::default(),
                VideoFrameDecodeRequest {
                    resource_id: 7,
                    bytes: bytes.into(),
                    mime_type: "video/mp4",
                },
            )
            .poll()
            .expect("inline completion")
    };
    let frame = decode(&engine, &[0, 0, 0, 255]).unwrap();
    assert_eq!(frame.image.rgba8, [0, 0, 0, 255]);
    assert_eq!(&*frame.resource.uv_plane, &[128, 128]);
    assert_eq!(
        decode(&engine, &[1]).err().unwrap().kind(),
        io::ErrorKind::InvalidData
    );
    assert_eq!(
        decode(&DecodeEngine::default(), &[1]).err().unwrap().kind(),
        io::ErrorKind::Unsupported
    );
}
