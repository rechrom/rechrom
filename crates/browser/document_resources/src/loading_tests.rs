use super::*;
use dom::{
    persistent_document::{DOMAttribute, DOMNamespace},
    DOM,
};
use foundation::LifecycleInvalidation;
use std::{
    cell::{Cell, RefCell},
    io,
    rc::Rc,
    sync::Arc,
};
use loader::network::{RequestDestination, URLLoadOperation, URLLoader, URLRequest, URLResponse};

struct Operation {
    pending: usize,
    response: Option<io::Result<URLResponse>>,
    drops: Rc<Cell<usize>>,
}
impl URLLoadOperation for Operation {
    fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
        if self.pending > 0 {
            self.pending -= 1;
            return Ok(None);
        }
        self.response.take().transpose()
    }
}
impl Drop for Operation {
    fn drop(&mut self) {
        self.drops.set(self.drops.get() + 1);
    }
}
struct Loader {
    requests: Rc<RefCell<Vec<URLRequest>>>,
    pending: usize,
    response: Option<io::Result<URLResponse>>,
    drops: Rc<Cell<usize>>,
}
impl URLLoader for Loader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        self.requests.borrow_mut().push(request.clone());
        Ok(Box::new(Operation {
            pending: self.pending,
            response: self.response.take(),
            drops: self.drops.clone(),
        }))
    }
}
fn backend(
    response: io::Result<URLResponse>,
    pending: usize,
) -> (Rc<RefCell<Loader>>, Rc<Cell<usize>>) {
    let drops = Rc::new(Cell::new(0));
    (
        Rc::new(RefCell::new(Loader {
            requests: Rc::new(RefCell::new(vec![])),
            pending,
            response: Some(response),
            drops: drops.clone(),
        })),
        drops,
    )
}

struct Images;
impl image_decoders::image_decoder::ImageDecoder for Images {
    fn Decode(
        &mut self,
        input: &image_decoders::image_decoder::ImageDecodeInput<'_>,
    ) -> io::Result<image_decoders::image_decoder::DecodedImage> {
        assert_eq!(input.bytes, [1, 2, 3, 255]);
        Ok(image_decoders::image_decoder::DecodedImage {
            filename_extension: None,
            alpha_type: Default::default(),
            animation: image_resource::PaintImageAnimationMetadata::Known(
                image_resource::PaintImageAnimationInfo::confirmed_static(),
            ),
            width: 1,
            height: 1,
            orientation: Default::default(),
            hot_spot: None,
            animation_frames: Vec::new(),
            rgba8: input.bytes.into(),
        })
    }
}
struct DocumentImages;
impl image_resource::DocumentImageDecoder for DocumentImages {
    fn can_decode(&self, _: &[u8], _: &str) -> bool {
        false
    }
    fn create(
        &mut self,
        _: image_resource::ImageId,
        _: &[u8],
        _: &str,
        _: &image_resource::ContainerKey,
    ) -> io::Result<image_resource::CreatedDocumentImage> {
        panic!("ordinary image must use image decoder")
    }
}
#[derive(Default)]
struct Host {
    invalidations: RefCell<Vec<LifecycleInvalidation>>,
    failures: RefCell<Vec<(String, String)>>,
}
impl DocumentResourceHost for Host {
    fn InvalidateLifecycle(&self, invalidation: LifecycleInvalidation) {
        self.invalidations.borrow_mut().push(invalidation);
    }
    fn PresentVideoFrame(&self, _: u64, _: image_resource::VideoFrameResource) {
        panic!("no video fixture")
    }
    fn DocumentImageFrameChanged(&self, _: Arc<image_resource::DocumentImageFrame>) {
        panic!("no document image fixture")
    }
    fn DidFailResource(&self, url: &str, error: &str) {
        self.failures
            .borrow_mut()
            .push((url.to_owned(), error.to_owned()));
    }
}
#[derive(Default)]
struct Client {
    host: Host,
    style_sheet_events: Vec<(u64, String, bool)>,
    javascript: bool,
}
impl Client {
    fn delivered(&self) -> usize {
        self.host.invalidations.borrow().len() + self.host.failures.borrow().len()
    }
}
impl DocumentResourceFetcherClient for Client {
    fn Host(&self) -> &dyn DocumentResourceHost {
        &self.host
    }
    fn DispatchImageEvent(&mut self, _: u64, _: bool) {
        panic!("no JavaScript event dispatch")
    }
    fn DispatchStyleSheetEvent(&mut self, event: crate::LinkStyleEvent) {
        self.style_sheet_events.push((event.id, event.signature.to_string(), event.loaded));
    }
    fn HasJavaScript(&self) -> bool {
        self.javascript
    }
}
fn fetcher(backend: Rc<RefCell<dyn URLLoader>>) -> DocumentResourceFetcher {
    fetcher_with_document(backend).0
}

fn fetcher_with_document(
    backend: Rc<RefCell<dyn URLLoader>>,
) -> (DocumentResourceFetcher, Rc<RefCell<DOM>>) {
    fetcher_with_codec(backend, Rc::new(RefCell::new(Images)))
}

fn fetcher_with_codec(
    backend: Rc<RefCell<dyn URLLoader>>,
    codec: Rc<RefCell<dyn image_decoders::image_decoder::ImageDecoder>>,
) -> (DocumentResourceFetcher, Rc<RefCell<DOM>>) {
    use loader::fetch::decode::{default_decode_engine, DecodeServices, WebFontEngine};
    let decode = default_decode_engine(DecodeServices {
        bitmap_decoder: Some(codec),
        document_image_decoder: Some(Rc::new(RefCell::new(DocumentImages))),
        web_fonts: Some(std::sync::Arc::new(WebFontEngine)),
        ..Default::default()
    });
    let resources = loader::fetch::default_resource_fetch_engine(loader::fetch::ResourceFetchContext::new(
        backend,
        decode,
        "https://page.test/root/entry".into(),
        Default::default(),
    ));
    // Relative subresources resolve against the committed Document's base.
    let mut document = DOM::new();
    document.GetDocumentMut().SetDocumentURL(resources.Context().DocumentURL());
    let document = Rc::new(RefCell::new(document));
    (
        DocumentResourceFetcher::WithEngine(
            resources,
            document.clone(),
            &layout::values::FrameEnvironment::default(),
        ),
        document,
    )
}

#[test]
fn dynamic_link_stylesheet_uses_stylesheet_resource_and_enters_document_cssom() {
    let (backend, drops) = backend(
        Ok(URLResponse {
            final_url: "https://cdn.test/theme/final.css".into(),
            body: b":root{--theme-color:#fff}.card{color:var(--theme-color)}".to_vec(),
            mime_type: "text/css".into(),
            ..Default::default()
        }),
        1,
    );
    let (fetcher, document) = fetcher_with_document(backend.clone());
    let owner_node_id = {
        let mut owner = document.borrow_mut();
        let document = owner.GetDocumentMut();
        let link = document.CreateElement(
            DOMNamespace::kHTML,
            "link".into(),
            vec![
                DOMAttribute {
                    local_name: "rel".into(),
                    value: "stylesheet".into(),
                    ..Default::default()
                },
                DOMAttribute {
                    local_name: "href".into(),
                    value: "theme.css".into(),
                    ..Default::default()
                },
            ],
        );
        document.AppendChild(document.Root(), link);
        document.Node(link).Id()
    };

    assert_eq!(fetcher.QueueReferencedStyleSheets().unwrap(), 1);
    let requests = backend.borrow().requests.borrow().clone();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://page.test/root/theme.css");
    assert_eq!(requests[0].destination, RequestDestination::kStyleSheet);
    let mut client = Client {
        javascript: true,
        ..Default::default()
    };
    assert_eq!(fetcher.PollPendingStyleSheetsWithBudget(&mut client, 1), 0);
    assert!(fetcher.HasPendingStyleSheets());
    assert_eq!(fetcher.PollPendingStyleSheetsWithBudget(&mut client, 1), 1);
    assert!(!fetcher.HasPendingStyleSheets());
    let owner = document.borrow();
    let sheet = owner
        .GetDocument()
        .StyleSheets(None)
        .iter()
        .find(|sheet| sheet.owner_node_id == owner_node_id)
        .expect("dynamic link sheet must be attached to its DOM owner");
    assert_eq!(sheet.rules.len(), 2);
    assert_eq!(client.delivered(), 0);
    assert_eq!(
        client.style_sheet_events,
        vec![(
            owner_node_id,
            "theme.css\0stylesheet\0\0false\0".into(),
            true
        )]
    );
    assert_eq!(drops.get(), 1);
    drop(owner);

    // Removing and reinserting the same link must restart discovery. A
    // pending response for an old attachment must not restore a removed sheet.
    let link = {
        let mut owner = document.borrow_mut();
        let tree = owner.GetDocumentMut();
        let link = tree.FindNodeById(owner_node_id).unwrap();
        tree.Remove(link);
        assert!(tree.StyleSheets(None).is_empty());
        tree.AppendChild(tree.Root(), link);
        link
    };
    let fetcher = Rc::new(fetcher);
    let discovery = ConnectedResourceDiscovery::new(document.clone());
    discovery.SetResources(fetcher.clone());
    discovery.PrepareSubtree(link, true).unwrap();
    assert!(fetcher.HasPendingStyleSheets());
    assert_eq!(fetcher.QueueReferencedStyleSheets().unwrap(), 0);
    document.borrow_mut().GetDocumentMut().Remove(link);
    fetcher.LoadPendingStyleSheets(&mut client);
    assert!(!fetcher.HasPendingStyleSheets());
    assert_eq!(client.style_sheet_events.len(), 1);
    assert!(document.borrow().GetDocument().StyleSheets(None).is_empty());
}

#[test]
fn static_png_publishes_in_one_poll_without_an_executor_or_page_pixel_decode() {
    use image_decoders::image_decoder::{DecodedImage, ImageDecodeInput, ImageDecoder, ImageFrameMetadata};
    use image_decoders::skia_image_decoder::SkiaImageDecoder;
    use image_resource::platform_resources::{PlatformImageResource, PlatformImageVariant, PlatformResourceScale};

    struct Headers;
    impl ImageDecoder for Headers {
        fn BackgroundFactory(&self) -> Option<loader::fetch::decode::BitmapDecoderFactory> {
            SkiaImageDecoder.BackgroundFactory()
        }
        fn DecodeSize(&mut self, input: &ImageDecodeInput<'_>) -> io::Result<Option<ImageFrameMetadata>> {
            SkiaImageDecoder.DecodeSize(input)
        }
        fn Decode(&mut self, _: &ImageDecodeInput<'_>) -> io::Result<DecodedImage> {
            panic!("pixel production belongs to the generated image")
        }
    }
    let bytes = PlatformImageVariant {
        resource: PlatformImageResource::BrokenImage,
        scale: PlatformResourceScale::Scale100,
    }.EncodedBytes();
    let (backend, _) = backend(Ok(URLResponse {
        final_url: "https://page.test/root/image.png".into(),
        body: bytes.to_vec(),
        mime_type: "image/png".into(),
        ..Default::default()
    }), 0);
    let (fetcher, _document) = fetcher_with_codec(backend, Rc::new(RefCell::new(Headers)));
    fetcher.QueueImage("image.png", None).unwrap();
    let mut client = Client::default();
    assert_eq!(fetcher.PollPendingImagesWithBudget(&mut client, 1), 1);
    assert!(!fetcher.HasPendingImages());
    let image = &fetcher.Images()[0];
    assert_eq!((image.width, image.height), (14, 16));
    assert!(image.IsLazyGenerated());
    assert!(image.BitmapPixels().is_none());
    assert_eq!(image.AcquireBitmapPixels().unwrap().len(), 14 * 16 * 4);
}

#[test]
fn fetcher_deduplicates_image_requests_and_delivers_only_completed_mutations() {
    let (backend, drops) = backend(
        Ok(URLResponse {
            final_url: "https://page.test/root/image.png".into(),
            body: vec![1, 2, 3, 255],
            mime_type: "image/png".into(),
            ..Default::default()
        }),
        1,
    );
    let fetcher = fetcher(backend.clone());
    let mut client = Client::default();
    fetcher.QueueImage("image.png", None).unwrap();
    fetcher.QueueImage("image.png", None).unwrap();
    assert_eq!(backend.borrow().requests.borrow().len(), 1);
    assert_eq!(
        backend.borrow().requests.borrow()[0].url,
        "https://page.test/root/image.png"
    );
    assert_eq!(
        backend.borrow().requests.borrow()[0].referrer,
        "https://page.test/root/entry"
    );
    assert_eq!(
        backend.borrow().requests.borrow()[0].destination,
        RequestDestination::kImage
    );
    assert_eq!(fetcher.PollPendingImages(&mut client), 0);
    assert!(fetcher.HasPendingImages());
    assert_eq!(client.delivered(), 0);
    assert_eq!(fetcher.PollPendingImages(&mut client), 1);
    assert!(!fetcher.HasPendingImages());
    assert!(
        client.host.failures.borrow().is_empty(),
        "unexpected image failure: {:?}",
        client.host.failures.borrow()
    );
    assert_eq!(
        client.host.invalidations.borrow().as_slice(),
        [LifecycleInvalidation::STYLE | LifecycleInvalidation::LAYOUT]
    );
    {
        let images = fetcher.Images();
        assert_eq!(images.len(), 1);
        let image = &images[0];
        assert_eq!(image.width, 1);
        assert!(image.is_cors_same_origin);
        assert_eq!(image.BitmapPixels().unwrap().as_slice(), [1, 2, 3, 255]);
    }
    assert_eq!(fetcher.PollPendingImages(&mut client), 0);
    assert_eq!(drops.get(), 1);
}

#[test]
fn redirected_cross_origin_image_retains_tainted_origin_provenance() {
    let (backend, _) = backend(
        Ok(URLResponse {
            final_url: "https://cdn.test/image.png".into(),
            body: vec![1, 2, 3, 255],
            mime_type: "image/png".into(),
            ..Default::default()
        }),
        0,
    );
    let fetcher = fetcher(backend);
    let mut client = Client::default();
    fetcher.QueueImage("image.png", None).unwrap();
    assert_eq!(fetcher.PollPendingImages(&mut client), 1);

    assert!(
        client.host.failures.borrow().is_empty(),
        "unexpected image failure: {:?}",
        client.host.failures.borrow()
    );
    assert!(!fetcher.Images()[0].is_cors_same_origin);
}

#[test]
fn lazy_image_does_not_delay_load_and_an_eager_consumer_promotes_it() {
    let (backend, _) = backend(Ok(URLResponse::default()), 10);
    let fetcher = fetcher(backend.clone());
    fetcher
        .QueueImageWithLoadBlocking("shared.png", None, false)
        .unwrap();
    assert!(!fetcher.HasPendingImages());
    assert!(!fetcher.HasPendingLoadBlockingImages());
    assert!(backend.borrow().requests.borrow().is_empty());
    fetcher
        .QueueImageWithLoadBlocking("shared.png", None, true)
        .unwrap();
    assert!(fetcher.HasPendingImages());
    assert!(fetcher.HasPendingLoadBlockingImages());
    assert_eq!(backend.borrow().requests.borrow().len(), 1);
}

#[test]
fn visible_lazy_image_uses_high_but_not_render_blocking_priority() {
    struct PriorityOperation(Rc<RefCell<Vec<loader::network::ResourceLoadPriority>>>);
    impl URLLoadOperation for PriorityOperation {
        fn SetPriority(&mut self, priority: loader::network::ResourceLoadPriority) {
            self.0.borrow_mut().push(priority);
        }

        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            Ok(None)
        }
    }

    struct PriorityLoader(Rc<RefCell<Vec<loader::network::ResourceLoadPriority>>>);
    impl URLLoader for PriorityLoader {
        fn Load(&mut self, _: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            Ok(Box::new(PriorityOperation(self.0.clone())))
        }
    }

    let priorities = Rc::new(RefCell::new(Vec::new()));
    let fetcher = fetcher(Rc::new(RefCell::new(PriorityLoader(priorities.clone()))));
    fetcher
        .QueueImageWithLoadBlocking("visible-lazy.jpg", None, false)
        .unwrap();
    let sources = std::collections::HashSet::from(["visible-lazy.jpg".to_owned()]);
    assert_eq!(fetcher.StartVisibleImageSources(&sources).unwrap(), (1, 0));
    // A subsequent pass, leaving the viewport and returning must neither
    // lower the in-flight request nor issue a second High notification.
    assert_eq!(fetcher.StartVisibleImageSources(&sources).unwrap(), (0, 0));
    assert_eq!(fetcher.StartVisibleImageSources(&Default::default()).unwrap(), (0, 0));
    assert_eq!(fetcher.StartVisibleImageSources(&sources).unwrap(), (0, 0));
    assert_eq!(
        priorities.borrow().as_slice(),
        [loader::network::ResourceLoadPriority::High]
    );
}

#[test]
fn visible_image_is_polled_before_older_offscreen_image() {
    struct PollOrderOperation {
        url: String,
        polls: Rc<RefCell<Vec<String>>>,
    }
    impl URLLoadOperation for PollOrderOperation {
        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            self.polls.borrow_mut().push(self.url.clone());
            Ok(None)
        }
    }

    struct PollOrderLoader(Rc<RefCell<Vec<String>>>);
    impl URLLoader for PollOrderLoader {
        fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            Ok(Box::new(PollOrderOperation {
                url: request.url.clone(),
                polls: self.0.clone(),
            }))
        }
    }

    let polls = Rc::new(RefCell::new(Vec::new()));
    let fetcher = fetcher(Rc::new(RefCell::new(PollOrderLoader(polls.clone()))));
    fetcher
        .QueueImageWithLoadBlocking("offscreen-eager.jpg", None, true)
        .unwrap();
    fetcher
        .QueueImageWithLoadBlocking("visible-lazy.jpg", None, false)
        .unwrap();
    assert_eq!(
        fetcher
            .StartVisibleImageSources(&std::collections::HashSet::from([
                "visible-lazy.jpg".to_owned(),
            ]))
            .unwrap(),
        (1, 0)
    );
    assert_eq!(
        fetcher.PollPendingImagesWithBudget(&mut Client::default(), 1),
        0
    );
    assert_eq!(
        polls.borrow().as_slice(),
        [
            "https://page.test/root/visible-lazy.jpg",
            "https://page.test/root/offscreen-eager.jpg"
        ]
    );
}
struct FailingLoader(Rc<RefCell<Vec<String>>>);
impl URLLoader for FailingLoader {
    fn Load(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
        self.0.borrow_mut().push(request.url.clone());
        Err(io::Error::other("unavailable"))
    }
}
#[test]
fn font_fallback_progresses_one_poll_pass_at_a_time_and_keeps_failure_callbacks() {
    let requests = Rc::new(RefCell::new(vec![]));
    let (fetcher, document) = fetcher_with_document(
        Rc::new(RefCell::new(FailingLoader(requests.clone()))),
    );
    crate::frame_fetch_context::InstallFrameFetchSecurity(&fetcher, document);
    // Compiled font sources already carry the stylesheet's base URL.
    let sheet = style::ParseCSSWithBase(
        std::rc::Rc::new(weborigin::URLProvider),
        "@font-face { font-family: X; src: url(a.ttf),url(b.ttf); }",
        "https://fonts.test/",
    );
    fetcher
        .QueueFontFace(&sheet.font_faces[0], "https://fonts.test/")
        .unwrap();
    fetcher.PrepareFontFaces();
    assert!(!fetcher.HasPendingFonts());
    let mut description = font_engine::description::FontDescription::default();
    description.SetFamily(&font_engine::description::SharedFontFamily::Create(
        foundation::AtomicString::FromUtf8(b"X"),
        font_engine::description::FontFamilyType::kFamilyName,
        None,
    ));
    fetcher.FontQueries().unwrap().RequestWebFonts(&description, &[65], false);
    fetcher.StartPendingFonts();
    let mut client = Client::default();
    assert!(fetcher.HasPendingFonts());
    assert_eq!(fetcher.PollPendingFonts(&mut client), 1);
    assert!(fetcher.HasPendingFonts());
    assert_eq!(requests.borrow().as_slice(), ["https://fonts.test/a.ttf"]);
    assert_eq!(fetcher.PollPendingFonts(&mut client), 1);
    assert!(!fetcher.HasPendingFonts());
    assert_eq!(
        requests.borrow().as_slice(),
        ["https://fonts.test/a.ttf", "https://fonts.test/b.ttf"]
    );
    assert_eq!(client.host.failures.borrow().len(), 2);
    assert!(client.host.invalidations.borrow().is_empty());
    assert_eq!(fetcher.PollPendingFonts(&mut Client::default()), 0);
}

#[test]
fn raw_handle_follows_the_original_transfer_and_retires_before_notification() {
    use loader::fetch::{
        RawResource, ResourceCancellationClient, ResourceLoadStatus, ResourceLoader,
    };

    struct Client(Rc<Cell<Option<u64>>>);
    impl ResourceCancellationClient for Client {
        fn ResourceCancelled(&self, id: u64, request: &URLRequest) {
            assert_eq!(self.0.take(), Some(id));
            assert_eq!(request.url, "https://page.test/a");
        }
    }

    let request = URLRequest {
        url: "https://page.test/a".into(),
        ..Default::default()
    };
    let (backend, drops) = backend(
        Ok(URLResponse {
            status_code: 200,
            ..Default::default()
        }),
        0,
    );
    let mut transfer = ResourceLoader::Start(&mut *backend.borrow_mut(), &request);
    let resource = RawResource::FromLoader(&transfer);
    assert_eq!(resource.Identity(), transfer.Identity());
    assert_eq!(resource.Request().unwrap().url, request.url);
    assert!(transfer.Poll());
    assert!(!transfer
        .StopForFetcher(|_| panic!("terminal load"))
        .unwrap());
    assert_eq!(resource.GetStatus(), ResourceLoadStatus::kComplete);

    let mut pending = ResourceLoader::Start(&mut *backend.borrow_mut(), &request);
    let handle = RawResource::FromLoader(&pending);
    let retired = Rc::new(Cell::new(None));
    let client: Rc<dyn ResourceCancellationClient> = Rc::new(Client(retired.clone()));
    handle.RegisterCancellationClient(&client);
    assert!(pending.StopForFetcher(|id| retired.set(Some(id))).unwrap());
    assert_eq!(handle.GetStatus(), ResourceLoadStatus::kCancelled);
    assert_eq!(retired.get(), None);
    assert!(!pending
        .StopForFetcher(|_| panic!("double retirement"))
        .unwrap());
    assert_eq!(drops.get(), 2);
}

#[test]
fn text_track_binds_before_failure_and_delivers_each_terminal_state_once() {
    use loader::fetch::{
        DocumentRequestOrigin, FrameFetchSecurity, ResourceLoadStatus, TextTrackResourceClient,
    };
    use loader::network::{FetchCredentialsMode, FetchMode, FetchRedirectMode};
    use weborigin::content_security_policy::{CSPRequestContext, CSPWorld};

    #[derive(Default)]
    struct Track {
        data: RefCell<Vec<(u64, Vec<u8>)>>,
        finished: RefCell<Vec<(u64, bool)>>,
    }
    impl TextTrackResourceClient for Track {
        fn DataReceived(&self, id: u64, data: &[u8]) {
            self.data.borrow_mut().push((id, data.to_vec()));
        }
        fn NotifyFinished(&self, id: u64, error: bool) {
            self.finished.borrow_mut().push((id, error));
        }
    }

    let url = "https://page.test/captions.vtt";
    let (backend, drops) = backend(
        Ok(URLResponse {
            final_url: url.into(),
            status_code: 200,
            body: b"WEBVTT\n\n".to_vec(),
            ..Default::default()
        }),
        1,
    );
    let (resources, owner) = fetcher_with_document(backend.clone());
    let track = Rc::new(Track::default());
    let client: Rc<dyn TextTrackResourceClient> = track.clone();
    let start = |mode| {
        let options = {
            let owner = owner.borrow();
            let doc = owner.GetDocument();
            RawResourceFetchOptions {
                security: FrameFetchSecurity(doc),
                context: CSPRequestContext::Track,
                world: CSPWorld::Main,
                requestor_origin: DocumentRequestOrigin(doc),
                mode,
                credentials: FetchCredentialsMode::SameOrigin,
                redirect: FetchRedirectMode::Follow,
            }
        };
        resources.FetchTextTrack(
            URLRequest {
                url: url.into(),
                ..Default::default()
            },
            options,
            Rc::downgrade(&client),
        )
    };
    let loaded = start(FetchMode::SameOrigin);
    assert_eq!(loaded.Request().destination, RequestDestination::kTrack);
    assert!(resources.HasPendingRawResources());
    assert_eq!(
        (0..8)
            .map(|_| resources.PollPendingRawResources())
            .sum::<usize>(),
        1
    );
    assert_eq!(loaded.Status(), ResourceLoadStatus::kComplete);
    assert!(!resources.HasPendingRawResources());
    assert_eq!(
        *track.data.borrow(),
        [(loaded.Identity(), b"WEBVTT\n\n".to_vec())]
    );
    assert_eq!(*track.finished.borrow(), [(loaded.Identity(), false)]);

    let blocked = start(FetchMode::NoCors);
    assert_eq!(blocked.Status(), ResourceLoadStatus::kFailed);
    assert_eq!(track.finished.borrow().len(), 1);
    blocked.FinishBlockedRequestAfterClientBinding();
    blocked.FinishBlockedRequestAfterClientBinding();
    resources.PollPendingRawResources();

    let pending = start(FetchMode::Cors);
    resources.StopFetching().unwrap();
    resources.DetachDocumentFetchContext().unwrap();
    assert_eq!(pending.Status(), ResourceLoadStatus::kCancelled);
    assert!(!resources.HasPendingRawResources());
    assert_eq!(backend.borrow().requests.borrow().len(), 2);
    assert_eq!(drops.get(), 2);
    assert_eq!(
        *track.finished.borrow(),
        [
            (loaded.Identity(), false),
            (blocked.Identity(), true),
            (pending.Identity(), true),
        ]
    );
}

#[test]
fn keepalive_stop_releases_quota_before_reentrant_ping_and_detaches_both() {
    use loader::fetch::{RawResource, ResourceCancellationClient, ResourceLoadStatus};
    use weborigin::content_security_policy::CSPWorld;

    #[derive(Clone, Default)]
    struct Network(Rc<Cell<usize>>);
    impl URLLoader for Network {
        fn Load(&mut self, _: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            panic!("must use native keepalive")
        }
        fn LoadKeepalive(&mut self, request: &URLRequest) -> io::Result<Box<dyn URLLoadOperation>> {
            assert_eq!(request.body.len(), 65536);
            Ok(Box::new(self.clone()))
        }
    }
    impl URLLoadOperation for Network {
        fn Poll(&mut self) -> io::Result<Option<URLResponse>> {
            Ok(None)
        }
        fn DetachForKeepalive(&mut self) -> io::Result<()> {
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }
    struct Ping {
        resources: DocumentResourceFetcher,
        owner: Rc<RefCell<DOM>>,
        next: Cell<Option<RawResource>>,
    }
    impl Ping {
        fn send(&self) -> RawResource {
            crate::ping_loader::SendLinkAuditPing(
                &self.resources,
                self.owner.borrow().GetDocument(),
                None,
                URLRequest {
                    url: "https://page.test/ping".into(),
                    method: "POST".into(),
                    body: vec![0; 65536],
                    ..Default::default()
                },
                CSPWorld::Main,
            )
        }
    }
    impl ResourceCancellationClient for Ping {
        fn ResourceCancelled(&self, _: u64, _: &URLRequest) {
            assert!(self.next.replace(Some(self.send())).is_none());
        }
    }
    let network = Network::default();
    let (resources, owner) = fetcher_with_document(Rc::new(RefCell::new(network.clone())));
    let ping = Rc::new(Ping {
        resources,
        owner,
        next: Cell::new(None),
    });
    let first = ping.send();
    assert_eq!(first.GetStatus(), ResourceLoadStatus::kLoading);
    assert_eq!(ping.send().GetStatus(), ResourceLoadStatus::kFailed);
    let client: Rc<dyn ResourceCancellationClient> = ping.clone();
    first.RegisterCancellationClient(&client);
    ping.resources.StopFetching().unwrap();
    let next = ping.next.take().expect("synchronous cancellation");
    assert_eq!(first.GetStatus(), ResourceLoadStatus::kCancelled);
    assert_ne!(first.Identity(), next.Identity());
    assert_eq!(next.GetStatus(), ResourceLoadStatus::kLoading);
    assert_eq!(network.0.get(), 1);

    ping.resources.DetachDocumentFetchContext().unwrap();
    assert_eq!(next.GetStatus(), ResourceLoadStatus::kCancelled);
    assert_eq!(network.0.get(), 2);
    assert!(!ping.resources.HasPendingRawResources());
    assert_eq!(ping.send().GetStatus(), ResourceLoadStatus::kFailed);
}
