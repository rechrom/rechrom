// Drive DragController's image resource path and the retained DataTransfer
// resource through the same image receiver, independently of link and node replay.
use super::super::layout_output_tests::id;
use super::*;
use interaction::embedder::frame::{DragImageRequest, DragImageResult};
use raster::{DragImageSource, IImageDragEngine, ImageDragEngine};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Images(AtomicUsize);

impl IImageDragEngine for Images {
    fn Draw(
        &self,
        source: DragImageSource<'_>,
        scale: (f32, f32),
        opacity: f32,
    ) -> io::Result<Option<image_resource::ImmutableImageBitmap>> {
        match (self.0.fetch_add(1, Relaxed), &source) {
            (0, DragImageSource::Document { size, .. }) => {
                assert_eq!(*size, (8, 8));
                assert_eq!(opacity, 0.75);
            }
            (
                1 | 2,
                DragImageSource::Image {
                    respect_orientation,
                    ..
                },
            ) => {
                assert!(*respect_orientation);
                assert_eq!(opacity, 1.);
            }
            (3, DragImageSource::Bitmap(_)) => assert_eq!(scale, (2., 2.)),
            _ => panic!("unexpected image drag call"),
        }
        ImageDragEngine.Draw(source, scale, opacity)
    }
}

#[test]
fn resource_drag_uses_the_live_image_without_retaining_page_raster() {
    crate::test_thread::run(|| {
        let context = crate::BrowserContext::default();
        let allocator = context.memory_allocator.child("Page");
        let fonts = raster::ReplayFonts::new(context.options.fonts.render);
        let images = Arc::new(Images(AtomicUsize::new(0)));
        let engine = crate::NewPageRasterEngine(
            raster::RasterComponents {
                drag: Arc::new(raster::DragReplayEngine::new(
                    Box::new(raster::LinkDragEngine::new(fonts.clone())),
                    Box::new(raster::RecordDragEngine::new(fonts)),
                    images.clone(),
                )),
                ..Default::default()
            },
            allocator.child("Raster"),
        );
        let owner = Arc::downgrade(&engine);
        let styles = crate::StyleComponents::default();
        let rendering = PageRendering::new(
            DocumentEngines::default_in(&allocator, styles.clone()),
            std::rc::Rc::new(crate::DocumentParserEngine::default()),
            crate::page_resource_fetch_engine(),
            crate::page_decode_engine(Default::default()),
            None,
            None,
            Some(default_page_paint(&allocator, styles)),
            Some(Box::new(MainCompositor::new(
                Rc::new(RefCell::new(crate::LayerizeEngine::default())),
                engine,
            ))),
            Some(crate::InteractionModule::default()),
            None,
        );
        let mut config = PageConfig::new(&context, 64., 64., rendering);
        config.allocator = Some(allocator);
        config.scripts = crate::ScriptConfig::Enabled;
        let mut page = Page::new(config).unwrap();
        page.ParseDocumentSource(
            r#"<!doctype html><body style="margin:0"><img id="picture" width="8" height="8"
            src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='8' height='8'%3E%3Crect width='8' height='8' fill='red'/%3E%3C/svg%3E">"#,
        ).unwrap();
        page.RunTask().unwrap();
        for _ in 0..16 {
            if !page.IsLoading() {
                break;
            }
            page.RunTask().unwrap();
        }
        assert!(!page.IsLoading());
        let mut target = vec![0; 64 * 64];
        page.PaintInto(64, 64, 1., &mut target, renderer::PixelFormat::Rgba8888, 64)
            .unwrap();
        let host = frame_view_host::FrameViewHost::Binding(page.state.MainFrame()).unwrap();
        let request = DragImageRequest::Resource {
            node: id(&page.state, "picture"),
            size: (4, 4),
        };
        let DragImageResult::Image(Some(image)) =
            host.host.PaintDragImage(host.frame, request).unwrap()
        else {
            panic!("missing document image");
        };
        assert_eq!((image.width, image.height), (4, 4));
        assert_eq!(&image.rgba8[..4], &[255, 0, 0, 191]);
        let content = dom::persistent_document::DOMImageResourceContent::Pending();
        let cached = {
            let frame = page.state.MainFrame();
            let bindings = frame.WindowDOMHost(
                page.state.WindowAgent().unwrap(),
                &frame.CurrentDocument().unwrap(),
            );
            bindings.retain_drag_image.unwrap()(content.clone())
        };
        assert!(cached.Bitmap().is_none());
        drop(page);
        assert!(owner.upgrade().is_none());
        // Only the image child survives. Read each new snapshot when requested.
        let set = |color: [u8; 4]| {
            content.SetImageSnapshot(Arc::new(image_resource::PaintImage {
                width: 2,
                height: 1,
                orientation: image_resource::ImageOrientation::kRotate90,
                content: image_resource::PaintImageContent::bitmap(color.repeat(2)),
                ..Default::default()
            }))
        };
        set([0, 255, 0, 255]);
        let first = cached.Bitmap().unwrap();
        assert_eq!((first.width, first.height), (1, 2));
        assert_eq!(&first.rgba8[..4], &[0, 255, 0, 255]);
        set([0, 0, 255, 255]);
        let next = cached.BitmapScaled(2.).unwrap();
        assert_eq!((next.width, next.height), (2, 4));
        assert_eq!(&next.rgba8[..4], &[0, 0, 255, 255]);
        assert_eq!(images.0.load(Relaxed), 4);
        drop(cached);
        assert_eq!(Arc::strong_count(&images), 1);
    });
}
