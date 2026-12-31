#![allow(non_snake_case)]

use std::collections::{BTreeMap, HashMap};
use std::ffi::c_char;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use crate::svg_view_spec::{ParsePreserveAspectRatio, ParseViewSpec};
use cssom::{CSSDeclaration, CSSKeyframesRule};
use dom::DOMLayoutMutations as _;
use dom::persistent_document::{DOMNamespace, DOMNode, PersistentDocument, SVGImageViewSpec, DOM};
use html_parser::xml_document_parser::ParseSVGDocumentBytes;
use image_resource::{
    ContainerKey, CreatedDocumentImage, DocumentImage, DocumentImageEffect, DocumentImageFrame,
    DocumentImageMutation, ImageId, IntrinsicSize, MutationCause,
};
use layout::LayoutRegistry;
use style::media_queries::MediaQueryEvaluator;
use style::parser::media_query_parser::ParseMediaQuerySet;
use style::media_queries::{MediaValuesCached, MediaValuesCachedData};
use style::PreferredColorScheme;

unsafe extern "C" {
    fn strtod(input: *const c_char, end: *mut *mut c_char) -> f64;
}

fn PreferredScheme(value: u8) -> PreferredColorScheme {
    // ContainerKey uses the renderer-neutral image encoding: 0 is light and
    // 1 is dark. Blink's mojom enum orders dark before light.
    if value == 1 {
        PreferredColorScheme::kDark
    } else {
        PreferredColorScheme::kLight
    }
}

// cpp: image_decoder/svg_image_decoder.h:8-20
pub struct SVGImageDecoder {
    registry_: LayoutRegistry,
    // SVGImage's isolated document uses the same namespace-specific UA rules
    // as any other document (StyleResolver::ForEachUARulesForElement); its
    // StyleEngine selects them itself (CSSDefaultStyleSheets).
    /// The host Page's environment (Page::GetSettings, the web theme and
    /// FontCache). SVGImage::DataChanged creates its isolated Page with the
    /// host's settings copied (svg_image.cc:CopySettingsFrom); the container
    /// supplies the scale and color scheme.
    host_environment_: Arc<layout::values::FrameEnvironment>,
    /// The isolated page's static-data loads: ResourceFetcher::
    /// CreateResourceForStaticData (resource_fetcher.cc:1020-1118,1445-1457)
    /// over the embedding's data: URL decoder. SVG images allow no other
    /// subresource request (IsolatedSVGDocumentHost::LocalFrameClient::
    /// GetURLLoaderFactory, isolated_svg_document_host.cc:61-72).
    static_data_fetcher_: StaticDataFetcher,
    images: Option<Arc<dyn image_decoders::ImageProvider>>,
}

/// Decodes one data: URL into its body and MIME type
/// (platform/network/network_utils.cc ParseDataURL, which
/// ResourceFetcher::CreateResourceForStaticData uses). Supplied by the
/// embedding, which owns the loader.
pub type StaticDataFetcher = fn(&str) -> io::Result<(Vec<u8>, String)>;

/// Identity of the isolated documents' own image catalog entries. Their
/// records travel with the image document's PaintRecord resources; keep them
/// apart from the host fetcher's sequential ids.
static NEXT_NESTED_IMAGE_ID: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(1 << 52);

#[derive(Clone)]
struct TimedKeyframe {
    offset: f64,
    declarations: Vec<CSSDeclaration>,
}

#[derive(Clone)]
struct CSSImageAnimation {
    node_id: u64,
    effect_id: u64,
    duration: f64,
    delay: f64,
    iterations: f64,
    easing: String,
    keyframes: Vec<TimedKeyframe>,
}

struct SVGDocumentAnimation {
    resource_id: ImageId,
    document: DOM,
    style_engine: style::StyleEngine,
    engine: layout::LayoutEngine,
    paint_engine: paint::PaintEngine,
    /// The host environment the isolated Page's settings were copied from.
    host_environment: Arc<layout::values::FrameEnvironment>,
    /// The isolated Page's environment for the current container (its scale,
    /// color scheme and unit layout zoom over the host settings), and the
    /// root `<svg>` whose container SVGImage::SetContainerSize sizes.
    environment: Arc<layout::values::FrameEnvironment>,
    root_node_id: u64,
    /// The container changed since the isolated LocalFrameView last sent
    /// its environment to Layout.
    layout_environment_dirty: bool,
    intrinsic_sizing: SVGIntrinsicSizing,
    // SVGImage::intrinsic_size_ is resource-owned; per-use view/container
    // changes must not rewrite that immutable resource dimension identity.
    resource_intrinsic_size: IntrinsicSize,
    /// SVGImage::GetNaturalDimensions for the resource's view specification
    /// (svg_image.cc:238-265): the natural sizing Layout and Style read.
    /// `resource_intrinsic_size` is only its default-object-size concrete
    /// size, the raster record's source space.
    resource_natural_sizing: image_resource::ImageNaturalSizing,
    resource_view_specification: String,
    container: ContainerKey,
    containers: Vec<ContainerKey>,
    frames: HashMap<ContainerKey, (Duration, Arc<DocumentImageFrame>)>,
    revision: u64,
    animations: Vec<CSSImageAnimation>,
    last_sample: Option<AnimationSampleBatch>,
    load_state: IsolatedSVGLoadState,
    /// IsolatedSVGDocumentHost::async_load_task_handle_: the posted
    /// AsyncLoadCompleted task (isolated_svg_document_host.cc:224-227). The
    /// document image has no task runner of its own; the task runs at the
    /// next turn the owner gives it (the requested BeginFrame).
    async_load_task_pending: bool,
    /// The isolated Document's image catalog (the PaintImages its
    /// ImageResourceContents hold), which its LocalFrameView hands Layout.
    images: Arc<[layout::values::PaintImage]>,
}

// Source: core/svg/graphics/isolated_svg_document_host.h:93-102;
// .cc:101-102,166-176,212-239.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IsolatedSVGLoadState {
    NotStarted,
    Pending,
    WaitingForAsyncLoadCompletion,
    Completed,
}
impl IsolatedSVGLoadState {
    fn Begin(&mut self) {
        assert_eq!(*self, Self::NotStarted);
        *self = Self::Pending;
    }
    /// The end of the IsolatedSVGDocumentHost constructor
    /// (isolated_svg_document_host.cc:166-175): a document whose load event
    /// has not fired yet waits for its asynchronous loads.
    fn FinishConstruction(&mut self) {
        match *self {
            Self::Pending => *self = Self::WaitingForAsyncLoadCompletion,
            Self::Completed => {}
            Self::NotStarted | Self::WaitingForAsyncLoadCompletion => {
                unreachable!("IsolatedSVGDocumentHost constructed twice")
            }
        }
    }
    /// IsolatedSVGDocumentHost::LoadCompleted (isolated_svg_document_host.cc:
    /// 212-234), from LocalFrameClient::DispatchDidHandleOnloadEvents.
    /// Returns true when AsyncLoadCompleted is posted.
    fn LoadCompleted(&mut self) -> bool {
        match *self {
            Self::Pending => {
                *self = Self::Completed;
                false
            }
            Self::WaitingForAsyncLoadCompletion => true,
            Self::NotStarted | Self::Completed => unreachable!("SVG image load completed twice"),
        }
    }
    /// IsolatedSVGDocumentHost::AsyncLoadCompleted (.cc:236-239).
    fn AsyncLoadCompleted(&mut self) {
        assert_eq!(*self, Self::WaitingForAsyncLoadCompletion);
        *self = Self::Completed;
    }
    // Source: isolated_svg_document_host.h:76; svg_image.cc:375-378.
    fn CompletionState(self) -> image_resource::PaintImageCompletionState {
        if self == Self::Completed {
            image_resource::PaintImageCompletionState::Done
        } else {
            image_resource::PaintImageCompletionState::PartiallyDone
        }
    }
}

// cpp: core/layout/natural_sizing_info.h NaturalSizingInfo and
// core/layout/svg/layout_svg_root.cc UnscaledNaturalSizingInfo().  An SVG can
// legitimately provide one dimension, only a viewBox ratio, or neither.  Keep
// those states distinct until ConcreteObjectSize is applied; collapsing them
// into a fixed bitmap size loses the SVG intrinsic-size contract at the image
// decoder boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct SVGIntrinsicSizing {
    width: Option<f64>,
    height: Option<f64>,
    aspect_ratio: Option<(f64, f64)>,
    preserve_aspect_ratio_none: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct SVGImageViewInfo {
    target: Option<usize>,
    view_spec: Option<SVGImageViewSpec>,
}

fn DecodeURLFragment(fragment: &str) -> String {
    let bytes = fragment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut cursor = 0;
    while cursor < bytes.len() {
        if bytes[cursor] == b'%' && cursor + 2 < bytes.len() {
            let digit = |byte: u8| match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                b'A'..=b'F' => Some(byte - b'A' + 10),
                _ => None,
            };
            if let (Some(high), Some(low)) = (digit(bytes[cursor + 1]), digit(bytes[cursor + 2])) {
                decoded.push(high * 16 + low);
                cursor += 3;
                continue;
            }
        }
        decoded.push(bytes[cursor]);
        cursor += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

fn FindFragmentTarget(document: &PersistentDocument, id: &str) -> Option<usize> {
    (0..document.NodeCount()).find(|&node| {
        document.Node(node).Type() == dom::persistent_document::DOMNodeType::kElement
            && document
                .Node(node)
                .FindAttribute("id")
                .is_some_and(|attribute| attribute.value == id)
    })
}

fn CreateSVGImageViewInfo(
    document: &PersistentDocument,
    fragment: &str,
) -> io::Result<Option<SVGImageViewInfo>> {
    if fragment.is_empty() {
        return Ok(None);
    }
    let fragment = DecodeURLFragment(fragment);
    if fragment.starts_with("xywh=") {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "SVG spatial media fragments (xywh) are not translated",
        ));
    }
    let target = FindFragmentTarget(document, &fragment);
    let view_spec = ParseViewSpec(&fragment, target.map(|target| document.Node(target)))?;
    if view_spec.is_none() && target.is_none() {
        return Ok(None);
    }
    Ok(Some(SVGImageViewInfo { target, view_spec }))
}

fn ApplySVGImageViewInfo(document: &mut DOM, fragment: &str) -> io::Result<()> {
    let root = FindSVG(document.GetDocument(), document.GetDocument().Root())
        .ok_or_else(|| io::Error::other("SVG image has no root svg element"))?;
    let view_info = CreateSVGImageViewInfo(document.GetDocument(), fragment)?;
    document.GetDocumentMut().SetSVGImageViewInfo(
        root,
        view_info.and_then(|info| info.target),
        view_info.and_then(|info| info.view_spec),
    );
    Ok(())
}

fn EffectiveIntrinsicSizing(
    document: &PersistentDocument,
    fragment: &str,
    mut sizing: SVGIntrinsicSizing,
) -> io::Result<SVGIntrinsicSizing> {
    // SVGImage::GetNaturalDimensions passes the active view specification's
    // viewBox to LayoutSVGRoot.  Explicit width+height remain the ratio owner;
    // otherwise the active viewBox supplies only an intrinsic ratio.
    if let Some([_, _, view_width, view_height]) = CreateSVGImageViewInfo(document, fragment)?
        .and_then(|info| info.view_spec)
        .and_then(|view| view.view_box)
    {
        if !(sizing.width.is_some() && sizing.height.is_some())
            && view_width > 0.0
            && view_height > 0.0
        {
            sizing.aspect_ratio = Some((view_width, view_height));
        }
    }
    // SVGImage::GetNaturalDimensions keeps Blink's stable compatibility
    // behavior for an authored preserveAspectRatio="none": partial intrinsic
    // dimensions are cleared after applying any override viewBox, so default
    // sizing supplies 300x150.
    if sizing.preserve_aspect_ratio_none && !(sizing.width.is_some() && sizing.height.is_some()) {
        sizing.width = None;
        sizing.height = None;
        sizing.aspect_ratio = None;
    }
    Ok(sizing)
}

fn EffectiveIntrinsicSize(
    document: &PersistentDocument,
    fragment: &str,
    sizing: SVGIntrinsicSizing,
) -> io::Result<IntrinsicSize> {
    let sizing = EffectiveIntrinsicSizing(document, fragment, sizing)?;

    // cpp: core/layout/natural_sizing_info.cc ConcreteObjectSizeImpl(), with
    // the CSS Images default object size used by LayoutImage (300x150).
    let size = layout_style::style::natural_sizing_info::ConcreteObjectSizeF(
        &NaturalSizingInfo(sizing),
        &gfx::SizeF::new(300.0, 150.0),
    );
    let (width, height) = (size.width(), size.height());
    if !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
        || width > 8192.0
        || height > 8192.0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "SVG image view intrinsic dimensions exceed the raster limit",
        ));
    }
    Ok(IntrinsicSize {
        width: width.ceil() as u32,
        height: height.ceil() as u32,
    })
}

fn NaturalSizingInfo(
    sizing: SVGIntrinsicSizing,
) -> layout_style::style::natural_sizing_info::NaturalSizingInfo {
    layout_style::style::natural_sizing_info::NaturalSizingInfo {
        size: gfx::SizeF::new(
            sizing.width.unwrap_or(0.0) as f32,
            sizing.height.unwrap_or(0.0) as f32,
        ),
        aspect_ratio: sizing.aspect_ratio.map_or_else(Default::default, |(w, h)| {
            gfx::SizeF::new(w as f32, h as f32)
        }),
        has_width: sizing.width.is_some(),
        has_height: sizing.height.is_some(),
    }
}

/// The same SVGImage::GetNaturalDimensions result as the renderer-neutral
/// value the image resource publishes to Layout and Style.
fn ImageNaturalSizingOf(sizing: SVGIntrinsicSizing) -> image_resource::ImageNaturalSizing {
    image_resource::ImageNaturalSizing {
        width: sizing.width,
        height: sizing.height,
        aspect_ratio: sizing.aspect_ratio,
    }
}

#[derive(Clone, Debug, PartialEq)]
struct AnimationSample {
    node_id: u64,
    effect_id: u64,
    declarations: Vec<CSSDeclaration>,
}

#[derive(Clone, Debug, PartialEq)]
struct AnimationSampleBatch {
    timeline_time: Duration,
    samples: Vec<AnimationSample>,
}

impl SVGImageDecoder {
    /// The embedding supplies the host Page's environment. Container
    /// geometry, scale and color scheme are applied per container.
    /// `static_data_fetcher` is the isolated page's data: URL loader.
    pub fn new(
        registry: &LayoutRegistry,
        environment: &layout::values::FrameEnvironment,
        static_data_fetcher: StaticDataFetcher,
        images: Option<Arc<dyn image_decoders::ImageProvider>>,
    ) -> Self {
        Self {
            registry_: registry.clone(),
            host_environment_: Arc::new(environment.clone()),
            static_data_fetcher_: static_data_fetcher,
            images,
        }
    }

    // cpp: image_decoder/svg_image_decoder.h:15-15
    // cpp: image_decoder/svg_image_decoder.cc:68-81
    pub fn CanDecode(&self, bytes: &[u8], mime_type: &str) -> bool {
        if foundation::SVG_DOCUMENTS.is_none() {
            return false;
        }
        if SVGLowerASCII(mime_type).contains("image/svg+xml") {
            return true;
        }
        let mut offset = 0;
        while offset < bytes.len() && bytes[offset].is_ascii_whitespace() {
            offset += 1;
        }
        const SVG: &[u8] = b"<svg";
        bytes.len() - offset >= SVG.len()
            && SVG
                .iter()
                .zip(&bytes[offset..])
                .all(|(expected, actual)| *expected == actual.to_ascii_lowercase())
    }

    // cpp: image_decoder/svg_image_decoder.cc:83-110
    // The first half of Decode, shared with the source document pipeline below.
    fn PrepareDocument(
        &self,
        bytes: &[u8],
        mime_type: &str,
    ) -> io::Result<(DOM, SVGIntrinsicSizing)> {
        if !self.CanDecode(bytes, mime_type) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "input is not an SVG image",
            ));
        }
        let mut document = ParseSVGDocumentBytes(bytes)?;
        let svg =
            FindSVG(document.GetDocument(), document.GetDocument().Root()).ok_or_else(|| {
                io::Error::new(io::ErrorKind::Other, "SVG image has no root svg element")
            })?;
        let svg = document.GetDocument().Node(svg);
        let width = NumberAttribute(svg, "width");
        let height = NumberAttribute(svg, "height");
        // LayoutSVGRoot derives a ratio from explicit dimensions only when
        // both are present.  With a missing dimension, viewBox is the ratio
        // owner but is not itself an intrinsic width or height.
        let aspect_ratio = width
            .zip(height)
            .or_else(|| ViewBoxSize(svg).filter(|(width, height)| *width > 0.0 && *height > 0.0));
        let intrinsic_sizing = SVGIntrinsicSizing {
            width,
            height,
            aspect_ratio,
            preserve_aspect_ratio_none: svg
                .FindAttribute("preserveAspectRatio")
                .and_then(|attribute| ParsePreserveAspectRatio(&attribute.value))
                .is_some_and(|preserve| preserve.preserve_none),
        };
        // The inert parser intentionally does not run Page's stylesheet
        // scheduler.  SVGImage owns an isolated document, so admit its inline
        // author sheets here before resolving the nested document.
        let style_nodes: Vec<_> = (0..document.GetDocument().NodeCount())
            .filter(|&index| {
                document
                    .GetDocument()
                    .Node(index)
                    .IsElement("style", DOMNamespace::kSVG)
                    || document.GetDocument().Node(index).IsHTMLElement("style")
            })
            .collect();
        for index in style_nodes {
            fn text(document: &PersistentDocument, index: usize, output: &mut String) {
                let node = document.Node(index);
                if node.Type() == dom::persistent_document::DOMNodeType::kText {
                    output.push_str(node.Data());
                }
                for &child in node.Children() {
                    text(document, child, output);
                }
            }
            let mut source = String::new();
            text(document.GetDocument(), index, &mut source);
            let mut sheet = style::ParseCSS(&source);
            sheet.owner_node_id = document.GetDocument().Node(index).Id();
            document.GetDocumentMut().AppendStyleSheet(sheet);
        }
        document
            .GetDocumentMut()
            .AppendStyleSheet(style::ParseCSS(concat!(
                "html,body{margin:0;padding:0;overflow:hidden;background:transparent;}",
                "html,body{width:100%;height:100%;}svg{display:block;}"
            )));
        Ok((document, intrinsic_sizing))
    }

    fn PrepareDocumentImage(
        &self,
        resource_id: ImageId,
        bytes: &[u8],
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<SVGDocumentAnimation> {
        let mut load_state = IsolatedSVGLoadState::NotStarted;
        load_state.Begin();
        let (mut document, intrinsic_sizing) = self.PrepareDocument(bytes, mime_type)?;
        let mut container = container.clone();
        ApplySVGImageViewInfo(&mut document, &container.view_specification)?;
        let intrinsic = EffectiveIntrinsicSize(
            document.GetDocument(),
            &container.view_specification,
            intrinsic_sizing,
        )?;
        let natural_sizing = ImageNaturalSizingOf(EffectiveIntrinsicSizing(
            document.GetDocument(),
            &container.view_specification,
            intrinsic_sizing,
        )?);
        if container.width == 0 && container.unrounded_size_bits.is_none() {
            container.width = intrinsic.width;
        }
        if container.height == 0 && container.unrounded_size_bits.is_none() {
            container.height = intrinsic.height;
        }
        let media = ImageMediaData(&container, self.host_environment_.prefers_reduced_motion);
        document.GetDocumentMut().UpdateSVGUseInstances();
        let mut style_engine = style::StyleEngine::new(&document);
        // The isolated page shares the host web theme but has an
        // EmptyChromeClient, whose WindowToViewportScalar returns its input
        // unchanged (empty_clients.h:204-206).
        style_engine.Apply(
            &mut document,
            style::mutation::StyleMutation::ThemeChanged(
                layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics {
                    scrollbar_up_arrow_width_dip: self
                        .host_environment_
                        .control_theme
                        .scrollbar_up_arrow
                        .map_or(0, |size| size.width),
                    window_to_viewport_scale: 1.0,
                },
            ),
        );
        style_engine.Apply(
            &mut document,
            style::mutation::StyleMutation::MediaChanged(media.clone()),
        );
        style_engine
            .Update(&mut document)
            .map_err(|error| io::Error::other(error.to_string()))?;
        // ForceSynchronousDocumentInstall has parsed the document and run
        // its load steps. An SVGImageElement's SVGImageLoader queued its
        // ImageLoader update (ImageLoader::UpdateFromElement ->
        // EnqueueImageLoadingMicroTask, image_loader.cc:640-691, holding
        // delay_until_do_update_from_element_), so the document's load event
        // waits for it; without one the load event has fired and
        // LoadCompleted ran synchronously (isolated_svg_document_host.cc:
        // 212-216). CSS images are requested by the style recalc above,
        // after that load event.
        let element_sources = SVGImageElementSources(document.GetDocument());
        if element_sources.is_empty() {
            load_state.LoadCompleted();
        }
        load_state.FinishConstruction();
        // The microtask checkpoint after SVGImage::DataChanged: each
        // ImageLoader::DoUpdateFromElement requests its static data, and the
        // style recalc's StyleFetchedImages theirs (ElementStyleResources::
        // LoadPendingImages). Only data: URLs load in an SVG image.
        let mut images: Arc<[layout::values::PaintImage]> = Arc::from(Vec::new());
        let mut sources = element_sources.clone();
        for (_, style_sources) in document.GetDocument().ReferencedStyleImageConsumers() {
            for source in style_sources.iter() {
                if !source.is_empty() && !sources.contains(source) {
                    sources.push(source.clone());
                }
            }
        }
        for source in sources {
            if document.GetDocument().ImageResourceFor(&source).is_some() {
                continue;
            }
            match LoadStaticDataImage(self.static_data_fetcher_, self.images.as_deref(), &source) {
                Ok(image) => {
                    let _ = dom::image_resource::ImageNotifyFinished(
                        &mut document,
                        &mut images,
                        source,
                        image,
                        None,
                    );
                }
                Err(_) => {
                    let _ = dom::image_resource::ImageNotifyFailed(&mut document, source);
                }
            }
        }
        // Every ImageLoader finished: Document::CheckCompleted dispatches the
        // load event, LocalFrameClient::DispatchDidHandleOnloadEvents ->
        // IsolatedSVGDocumentHost::LoadCompleted, which posts
        // AsyncLoadCompleted (isolated_svg_document_host.cc:218-228).
        let async_load_task_pending =
            !element_sources.is_empty() && load_state.LoadCompleted();
        let environment = MediaValuesCached::new(&media);
        let animations = CollectAnimations(document.GetDocument(), &environment)?;
        // LayoutNG records in layout-zoom coordinates. A document image's
        // container owns that coordinate space; inheriting the outer page's
        // scale while publishing an unscaled record size makes raster replay
        // apply the DPR a second time.
        let root = FindSVG(document.GetDocument(), document.GetDocument().Root())
            .expect("prepared SVG document has its root");
        let root_node_id = document.GetDocument().Node(root).Id();
        let isolated_environment = IsolatedEnvironment(&self.host_environment_, &container);
        Ok(SVGDocumentAnimation {
            resource_id,
            document,
            style_engine,
            engine: layout::LayoutEngine::new(&self.registry_),
            paint_engine: paint::PaintEngine::default(),
            host_environment: Arc::clone(&self.host_environment_),
            environment: isolated_environment,
            root_node_id,
            layout_environment_dirty: true,
            intrinsic_sizing,
            resource_intrinsic_size: intrinsic,
            resource_natural_sizing: natural_sizing,
            resource_view_specification: container.view_specification.clone(),
            containers: vec![container.clone()],
            frames: HashMap::new(),
            container,
            revision: 0,
            animations,
            last_sample: None,
            load_state,
            async_load_task_pending,
            images,
        })
    }
}

/// SVGImageElement::ImageSourceURL (SVGURIReference::href, then xlink:href;
/// svg_image_element.cc) of every SVG `<image>` in the isolated document,
/// the sources their SVGImageLoaders request. Keys match the Document image
/// catalog keys LayoutSVGImage resolves (LayoutObject::SVGImageResource).
fn SVGImageElementSources(document: &PersistentDocument) -> Vec<String> {
    let mut sources = Vec::new();
    for index in 0..document.NodeCount() {
        let element = document.Node(index);
        if !element.IsElement("image", DOMNamespace::kSVG) {
            continue;
        }
        let Some(href) = element
            .FindAttribute("href")
            .or_else(|| element.FindAttribute("xlink:href"))
            .map(|attribute| attribute.value.trim().to_owned())
            .filter(|href| !href.is_empty())
        else {
            continue;
        };
        if !sources.contains(&href) {
            sources.push(href);
        }
    }
    sources
}

/// One static-data image load of the isolated page: ResourceFetcher::
/// CreateResourceForStaticData (resource_fetcher.cc:1020-1118) serves a data:
/// URL synchronously, and ImageResourceContent::UpdateImage decodes it
/// through ImageDecoder::Create (image_resource_content.cc:485-603). Any
/// other URL is blocked: an SVG image makes no subresource request
/// (isolated_svg_document_host.cc:61-72), so its ImageLoader fails.
fn LoadStaticDataImage(
    fetcher: StaticDataFetcher,
    images: Option<&dyn image_decoders::ImageProvider>,
    source: &str,
) -> io::Result<layout::values::PaintImage> {
    if !source
        .get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data:"))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "SVG images load only data: URL subresources",
        ));
    }
    let decoder = images.and_then(|p| p.create_decoder())
        .ok_or_else(|| io::Error::other("bitmap decoder is not configured"))?;
    let (body, mime_type) = fetcher(source)?;
    use image_decoders::image_decoder::ImageDecodeInput;
    let decoded = decoder.borrow_mut().Decode(&ImageDecodeInput {
        bytes: &body,
        mime_type: &mime_type,
    })?;
    if let image_resource::PaintImageAnimationMetadata::Unavailable(error) = &decoded.animation {
        return Err(io::Error::new(io::ErrorKind::Unsupported, error.clone()));
    }
    let id = NEXT_NESTED_IMAGE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok(image_resource::PaintImage {
        id,
        paint_image_id: image_resource::PaintImageId::allocate(),
        // Source: platform/graphics/bitmap_image.cc:155-166; the static
        // data arrived complete.
        compositor_metadata: Ok(image_resource::PaintImageMetadata {
            animation: decoded.animation,
            completion_state: image_resource::PaintImageCompletionState::Done,
            is_multipart: false,
        }),
        revision: 1,
        width: decoded.width,
        height: decoded.height,
        // A data: URL response is same-origin for image tainting.
        is_cors_same_origin: true,
        orientation: decoded.orientation,
        hot_spot: decoded.hot_spot,
        alpha_type: decoded.alpha_type,
        is_lazy_generated: true,
        encoded_data: Some(body.into()),
        content: image_resource::PaintImageContent::bitmap(decoded.rgba8),
        ..Default::default()
    })
}

/// The isolated SVGImage Page's environment for one container: the host
/// Page's settings (SVGImage::DataChanged copies them into its Page,
/// svg_image.cc) with the container's device scale and preferred color
/// scheme. The nested PaintArtifact is replayed through the outer image
/// draw, whose transform already maps record_size into the destination, so
/// its layout coordinate space keeps a unit zoom independent from the host
/// page's DSF.
fn IsolatedEnvironment(
    host: &layout::values::FrameEnvironment,
    container: &ContainerKey,
) -> Arc<layout::values::FrameEnvironment> {
    Arc::new(layout::values::FrameEnvironment {
        device_pixel_ratio: container.device_pixel_ratio(),
        preferred_color_scheme: container.preferred_color_scheme,
        layout_zoom_factor: 1.0,
        ..host.clone()
    })
}

impl SVGDocumentAnimation {
    /// SVGImage::SetContainerSize (svg_image.cc) for a new container: the
    /// isolated Page's environment and its LocalFrameView size follow the
    /// container; Layout receives them before the next lifecycle update.
    fn UpdateContainerEnvironment(&mut self) {
        self.environment = IsolatedEnvironment(&self.host_environment, &self.container);
        self.layout_environment_dirty = true;
    }

    /// The isolated LocalFrameView hands Layout its environment through the
    /// typed doors, each sent by its Blink writer: Page::SetDeviceScaleFactor
    /// / Settings (`SetFrameEnvironment`), LocalFrameView::
    /// SetLayoutSizeInternal (`SetLayoutSize`) and SVGImage::SetContainerSize
    /// on the root LayoutSVGRoot (`SetDocumentImageContainer`). Layout rejects
    /// unchanged values itself.
    fn SendLayoutEnvironment(&mut self) {
        use layout::mutation::LayoutMutation;
        use layout::values::{IntSize, Size, ViewportGeometry};
        // The isolated Document's ImageResourceContents notify their
        // LayoutImageResource observers (ImageResourceContent::
        // NotifyObservers -> LayoutSVGImage::ImageChanged); Layout rejects
        // the unchanged catalog itself.
        self.engine.Apply(
            self.document.GetDocument(),
            LayoutMutation::ImagesChanged(Arc::clone(&self.images)),
        );
        if !self.layout_environment_dirty {
            return;
        }
        self.layout_environment_dirty = false;
        let document = self.document.GetDocument();
        self.engine.Apply(
            document,
            LayoutMutation::SetFrameEnvironment(Arc::clone(&self.environment)),
        );
        // The shared FontCache's resolved faces (FontCache::Get), which the
        // isolated Page reads as its host does.
        self.engine.Apply(document, LayoutMutation::FontCatalogChanged);
        self.engine.Apply(
            document,
            LayoutMutation::SetLayoutSize {
                available_size: Size {
                    width: f64::from(self.container.width),
                    height: f64::from(self.container.height),
                },
                viewport: Some(ViewportGeometry {
                    size: IntSize {
                        width: self.container.width as i32,
                        height: self.container.height as i32,
                    },
                    ..Default::default()
                }),
            },
        );
        // The container also makes the document an isolated SVG image, for
        // which ViewPainter::ShouldApplyRootBackgroundBehavior is false: its
        // root background stays an element decoration instead of being
        // transferred to the document canvas.
        self.engine.Apply(
            document,
            LayoutMutation::SetDocumentImageContainer(Some(layout::values::DocumentImageContainer {
                root_node_id: self.root_node_id,
                size: crate::svg_image_for_container::RootContainerSize(&self.container),
                scale: crate::svg_image_for_container::ContainerScale(&self.container),
            })),
        );
        self.engine
            .Apply(document, LayoutMutation::SetRootBackgroundBehavior(false));
    }

    fn Sample(&self, elapsed: Duration) -> AnimationSampleBatch {
        let samples = self
            .animations
            .iter()
            .map(|animation| AnimationSample {
                node_id: animation.node_id,
                effect_id: animation.effect_id,
                declarations: SampleAnimation(animation, elapsed.as_secs_f64()),
            })
            .collect();
        AnimationSampleBatch {
            timeline_time: elapsed,
            samples,
        }
    }

    fn RenderSample(
        &mut self,
        sample: AnimationSampleBatch,
    ) -> io::Result<Arc<DocumentImageFrame>> {
        // SVGImage::Draw always applies (or clears) view info before lifecycle
        // update. This is required when consecutive container variants select
        // different fragments on the same retained nested document.
        ApplySVGImageViewInfo(&mut self.document, &self.container.view_specification)?;
        for animation in &sample.samples {
            self.document.GetDocumentMut().SetAnimationStyle(
                animation.node_id,
                animation.effect_id,
                animation.declarations.clone(),
            );
        }
        self.document.GetDocumentMut().UpdateSVGUseInstances();
        self.style_engine.Apply(
            &mut self.document,
            style::mutation::StyleMutation::MediaChanged(ImageMediaData(
                &self.container,
                self.environment.prefers_reduced_motion,
            )),
        );
        self.style_engine
            .Update(&mut self.document)
            .map_err(|error| io::Error::other(error.to_string()))?;
        self.SendLayoutEnvironment();
        // Document::UpdateStyleAndLayoutTree's layout-tree stage: the
        // document mode (Document::SetCompatibilityMode), then attachment.
        self.document
            .UpdateLayoutTree(&mut self.engine, &dom::UserInteractionState::default());
        self.engine.Update(self.document.GetDocument(), layout::lifecycle::Until::PrePaint);
        let artifact = {
            let layout_output = self
                .engine
                .GetLayoutResult()
                .ok_or_else(|| io::Error::other("animated SVG layout produced no fragments"))?;
            let _svg_resources =
                self.engine
                    .Pointer()
                    .SVGResourceQueryScope()
                    .expect("SVG image Paint retains native resources");
            let artifact = self
                .paint_engine
                .Update(
                    paint::PaintUpdateInput {
                        layout: &layout_output,
                        dom: self.document.GetDocument(),
                        frames: None,
                        editing: Default::default(),
                        lifecycle: None,
                        document: None,
                    },
                    paint::Until::Paint,
                )
                .output
                .expect("Until::Paint commits")
                .IntoArtifact();
            artifact
        };
        if std::env::var_os("BROWSER_PROFILE_INPUT").is_some() {
            eprintln!(
                "svg-artifact-profile resource={} size={}x{} items={}",
                self.resource_id,
                self.container.width,
                self.container.height,
                artifact.items.len()
            );
            let access = paint::artifact::artifact_access();
            for item in artifact.AllOps(&access) {
                eprintln!(
                    "svg-artifact-item type={:?} node={} rect=({:.2},{:.2},{:.2},{:.2}) rgba=({:.3},{:.3},{:.3},{:.3}) opacity={:.3} masks={} canonical_filters_empty={}",
                    item.r#type,
                    item.node_id,
                    item.rect.x,
                    item.rect.y,
                    item.rect.width,
                    item.rect.height,
                    item.color.red,
                    item.color.green,
                    item.color.blue,
                    item.color.alpha,
                    item.opacity,
                    item.mask_layers.len(),
                    item.canonical_filters.is_empty()
                );
            }
        }
        let intrinsic_size = self.resource_intrinsic_size;
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| io::Error::other("document image revision exhausted"))?;
        let timeline_time = sample.timeline_time;
        self.last_sample = Some(sample);
        let record = Arc::new(paint::artifact::NewDocumentPaintArtifactRecord(
            artifact,
            intrinsic_size,
            IntrinsicSize {
                width: self.container.width,
                height: self.container.height,
            },
            self.container.clone(),
        ));
        let frame = Arc::new(DocumentImageFrame {
            resource_id: self.resource_id,
            revision: self.revision,
            // Source: image.cc:351-358; cc/paint/paint_image.cc:444-449.
            // SVG timeline animation mutates this record in its document
            // owner; a PaintRecord has one compositor image frame.
            animation_info: image_resource::PaintImageAnimationInfo {
                animation_type: if self.has_active_animation() {
                    image_resource::PaintImageAnimationType::Animated
                } else {
                    image_resource::PaintImageAnimationType::Static
                },
                repetition_count: image_resource::ANIMATION_NONE,
                frame_count: 1,
            },
            completion_state: self.load_state.CompletionState(),
            intrinsic_size,
            natural_sizing: Some(self.resource_natural_sizing),
            container_key: self.container.clone(),
            record,
        });
        self.frames
            .insert(self.container.clone(), (timeline_time, frame.clone()));
        Ok(frame)
    }

    fn RenderAt(&mut self, elapsed: Duration) -> io::Result<Arc<DocumentImageFrame>> {
        let sample = self.Sample(elapsed);
        self.RenderSample(sample)
    }
}

impl DocumentImage for SVGDocumentAnimation {
    /// StyleFetchedImage::ImageSize, cc:141-161. Preserve missing intrinsic
    /// dimensions and the viewBox ratio until the caller supplies its default.
    fn concrete_image_size(
        &self,
        multiplier: f32,
        default_size: (f32, f32),
    ) -> io::Result<Option<(f32, f32)>> {
        use layout_style::style::{
            natural_sizing_info::ConcreteObjectSizeF, style_image::StyleImage,
        };
        if !multiplier.is_finite()
            || multiplier <= 0.0
            || !default_size.0.is_finite()
            || !default_size.1.is_finite()
            || default_size.0 < 0.0
            || default_size.1 < 0.0
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid SVG default sizing geometry",
            ));
        }
        let sizing = EffectiveIntrinsicSizing(
            self.document.GetDocument(),
            &self.resource_view_specification,
            self.intrinsic_sizing,
        )?;
        let info = NaturalSizingInfo(sizing);
        let inverse = 1.0 / multiplier;
        let size = ConcreteObjectSizeF(
            &info,
            &gfx::SizeF::new(default_size.0 * inverse, default_size.1 * inverse),
        );
        let size = StyleImage::ApplyZoom(&size, multiplier);
        Ok(Some((size.width(), size.height())))
    }
    /// Source SVGImageForContainer::Create/GetPaintRecord and
    /// SVGImage::PaintRecordForCurrentFrame: same isolated document, live
    /// timeline and container owner, with immutable records retained per use.
    fn frame_for_container(
        &mut self,
        request: image_resource::DocumentImageBitmapRequest,
    ) -> io::Result<image_resource::DocumentImageBitmapFrame> {
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        let use_ = crate::svg_image_for_container::SVGImageContainerUse::CreateFloating(
            (request.width, request.height),
            request.zoom,
            // EventHandler::SelectCursor passes a null SVGImageViewInfo
            // (event_handler.cc:690-691), even for an authored URL fragment.
            "",
            request.preferred_color_scheme,
        )?;
        let elapsed = self
            .last_sample
            .as_ref()
            .map_or(Duration::ZERO, |sample| sample.timeline_time);
        let frame = if let Some((_, frame)) = self
            .frames
            .get(&use_.container)
            .filter(|(time, _)| *time == elapsed)
        {
            frame.clone()
        } else {
            // SVGImageForContainer retains a per-use PaintImage, not a
            // ResourceFetcher publication. Do not register this key as an
            // already-published document-paint consumer: a subsequent ordinary
            // SetContainer still has to return its FrameChanged commit.
            self.container = use_.container.clone();
            self.UpdateContainerEnvironment();
            self.RenderAt(elapsed)?
        };
        Ok(image_resource::DocumentImageBitmapFrame {
            frame,
            width: use_.image_size.0,
            height: use_.image_size.1,
        })
    }
    fn apply_mutation(
        &mut self,
        mutation: DocumentImageMutation,
    ) -> io::Result<Vec<DocumentImageEffect>> {
        // The isolated SVG document owns a complete Style/Layout/Paint
        // lifecycle. Its typed mutation boundary is therefore also its cppgc
        // allocation boundary; the application thread that hosts this object
        // does not need to know which mutation will allocate native style.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        match mutation {
            DocumentImageMutation::AdvanceTimeline {
                frame_time,
                begin_frame_sequence,
            } => {
                let sample = self.Sample(frame_time);
                if std::mem::take(&mut self.async_load_task_pending) {
                    // The posted IsolatedSVGDocumentHost::AsyncLoadCompleted
                    // runs: the document is loaded, and SVGImage::
                    // NotifyAsyncLoadCompleted tells the ImageObserver
                    // (ImageResourceContent::AsyncLoadCompleted, which
                    // notifies its observers so every use repaints with the
                    // completed image; svg_image.cc:843-846).
                    self.load_state.AsyncLoadCompleted();
                    let containers = self.containers.clone();
                    let mut effects = Vec::with_capacity(containers.len() + 1);
                    for container in containers {
                        self.container = container;
                        self.UpdateContainerEnvironment();
                        let frame = self.RenderSample(sample.clone())?;
                        effects.push(DocumentImageEffect::FrameChanged {
                            frame,
                            cause: MutationCause {
                                begin_frame_sequence,
                            },
                        });
                    }
                    if self.has_active_animation() {
                        effects.push(DocumentImageEffect::RequestBeginFrame);
                    }
                    return Ok(effects);
                }
                if self
                    .last_sample
                    .as_ref()
                    .is_some_and(|previous| previous.samples == sample.samples)
                {
                    return Ok(self
                        .has_active_animation()
                        .then_some(DocumentImageEffect::RequestBeginFrame)
                        .into_iter()
                        .collect());
                }
                let containers = self.containers.clone();
                let mut effects = Vec::with_capacity(containers.len() + 1);
                for container in containers {
                    self.container = container;
                    self.UpdateContainerEnvironment();
                    let frame = self.RenderSample(sample.clone())?;
                    effects.push(DocumentImageEffect::FrameChanged {
                        frame,
                        cause: MutationCause {
                            begin_frame_sequence,
                        },
                    });
                }
                if self.has_active_animation() {
                    effects.push(DocumentImageEffect::RequestBeginFrame);
                }
                Ok(effects)
            }
            DocumentImageMutation::SetContainer { container } => {
                if self.container == container && self.containers.contains(&container) {
                    return Ok(Vec::new());
                }
                self.container = container;
                if self.container.width == 0 && self.container.unrounded_size_bits.is_none() {
                    self.container.width = EffectiveIntrinsicSize(
                        self.document.GetDocument(),
                        &self.container.view_specification,
                        self.intrinsic_sizing,
                    )?
                    .width;
                }
                if self.container.height == 0 && self.container.unrounded_size_bits.is_none() {
                    self.container.height = EffectiveIntrinsicSize(
                        self.document.GetDocument(),
                        &self.container.view_specification,
                        self.intrinsic_sizing,
                    )?
                    .height;
                }
                if self.containers.contains(&self.container) {
                    self.UpdateContainerEnvironment();
                    return Ok(Vec::new());
                }
                self.containers.push(self.container.clone());
                self.UpdateContainerEnvironment();
                let frame = self.RenderAt(
                    self.last_sample
                        .as_ref()
                        .map_or(Duration::ZERO, |s| s.timeline_time),
                )?;
                Ok(vec![DocumentImageEffect::FrameChanged {
                    frame,
                    cause: MutationCause {
                        begin_frame_sequence: 0,
                    },
                }])
            }
            DocumentImageMutation::SetPreferredColorScheme { scheme } => {
                if self.container.preferred_color_scheme == scheme {
                    return Ok(Vec::new());
                }
                self.container.preferred_color_scheme = scheme;
                if !self.containers.contains(&self.container) {
                    self.containers.push(self.container.clone());
                }
                self.UpdateContainerEnvironment();
                let frame = self.RenderAt(
                    self.last_sample
                        .as_ref()
                        .map_or(Duration::ZERO, |s| s.timeline_time),
                )?;
                Ok(vec![DocumentImageEffect::FrameChanged {
                    frame,
                    cause: MutationCause {
                        begin_frame_sequence: 0,
                    },
                }])
            }
        }
    }

    fn has_active_animation(&self) -> bool {
        !self.animations.is_empty()
    }
}

impl image_resource::DocumentImageDecoder for SVGImageDecoder {
    fn can_decode(&self, bytes: &[u8], mime_type: &str) -> bool {
        self.CanDecode(bytes, mime_type)
    }

    fn create(
        &mut self,
        resource_id: ImageId,
        bytes: &[u8],
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<CreatedDocumentImage> {
        if foundation::SVG_DOCUMENTS.is_none() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        // This package owns the isolated Layout run, so a LayoutEngine
        // argument/runtime failure becomes an image decode error here instead
        // of escaping to the resource loader as a layout type.
        let created = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.CreateDocumentImage(resource_id, bytes, mime_type, container)
        }));
        match created {
            Ok(result) => result,
            Err(payload) => {
                use layout::lifecycle::LayoutEngineError;
                match payload.downcast_ref::<LayoutEngineError>() {
                    Some(LayoutEngineError::InvalidArgument(message)) => {
                        Err(io::Error::new(io::ErrorKind::InvalidInput, *message))
                    }
                    Some(LayoutEngineError::RuntimeError(message)) => Err(io::Error::other(*message)),
                    None => std::panic::resume_unwind(payload),
                }
            }
        }
    }
}

impl SVGImageDecoder {
    fn CreateDocumentImage(
        &mut self,
        resource_id: ImageId,
        bytes: &[u8],
        mime_type: &str,
        container: &ContainerKey,
    ) -> io::Result<CreatedDocumentImage> {
        // Creation performs the same isolated Style/Layout/Paint lifecycle as
        // later animation mutations and may allocate native ComputedStyle.
        let mut heap_scope = foundation::LayoutHeapScope::new();
        heap_scope.DeferCollection();
        let mut image = self.PrepareDocumentImage(resource_id, bytes, mime_type, container)?;
        let initial_frame = image.RenderAt(Duration::ZERO)?;
        // SVGImage::DataChanged returns kSizeAvailableAndLoadingAsynchronously
        // while the document host waits (svg_image.cc:925-928); the posted
        // AsyncLoadCompleted needs a turn of its own.
        let effects = (image.has_active_animation() || image.async_load_task_pending)
            .then_some(DocumentImageEffect::RequestBeginFrame)
            .into_iter()
            .collect();
        Ok(CreatedDocumentImage {
            initial_frame,
            image: Box::new(image),
            effects,
        })
    }
}

#[derive(Default)]
struct AnimationShorthand {
    name: String,
    duration: f64,
    delay: f64,
    iterations: f64,
    easing: String,
}

fn Seconds(value: &str) -> Option<f64> {
    let value = value.trim().to_ascii_lowercase();
    if let Some(ms) = value.strip_suffix("ms") {
        return ms.trim().parse::<f64>().ok().map(|value| value / 1000.0);
    }
    value
        .strip_suffix('s')
        .and_then(|seconds| seconds.trim().parse::<f64>().ok())
}

fn ParseAnimationShorthand(value: &str) -> Option<AnimationShorthand> {
    let value = value.split(',').next()?.trim();
    if value.eq_ignore_ascii_case("none") {
        return None;
    }
    let mut result = AnimationShorthand {
        duration: 0.0,
        delay: 0.0,
        iterations: 1.0,
        easing: "ease".into(),
        ..Default::default()
    };
    let mut time_count = 0;
    for token in value.split_ascii_whitespace() {
        if let Some(seconds) = Seconds(token) {
            if time_count == 0 {
                result.duration = seconds.max(0.0);
            } else if time_count == 1 {
                result.delay = seconds;
            }
            time_count += 1;
        } else if token.eq_ignore_ascii_case("infinite") {
            result.iterations = f64::INFINITY;
        } else if let Ok(iterations) = token.parse::<f64>() {
            result.iterations = iterations.max(0.0);
        } else if matches!(
            token.to_ascii_lowercase().as_str(),
            "linear" | "ease" | "ease-in" | "ease-out" | "ease-in-out" | "step-start" | "step-end"
        ) || token.to_ascii_lowercase().starts_with("cubic-bezier(")
            || token.to_ascii_lowercase().starts_with("steps(")
        {
            result.easing = token.to_ascii_lowercase();
        } else if !matches!(
            token.to_ascii_lowercase().as_str(),
            "normal"
                | "reverse"
                | "alternate"
                | "alternate-reverse"
                | "none"
                | "forwards"
                | "backwards"
                | "both"
                | "running"
                | "paused"
        ) {
            result.name = token.to_owned();
        }
    }
    (!result.name.is_empty() && result.duration > 0.0 && result.iterations > 0.0).then_some(result)
}

// Production Style expands the animation shorthand into its longhands before
// projecting accepted declarations into CSSOM. Consume that typed projection
// directly; the shorthand case remains for callers which construct a CSSOM
// rule without a parsed backing owner.
fn ParseAnimationDeclarations(declarations: &[CSSDeclaration]) -> Option<AnimationShorthand> {
    let mut result = AnimationShorthand {
        duration: 0.0,
        delay: 0.0,
        iterations: 1.0,
        easing: "ease".into(),
        ..Default::default()
    };
    let mut found = false;
    for declaration in declarations {
        let property = declaration.property.to_ascii_lowercase();
        let first = declaration
            .value
            .split(',')
            .next()
            .unwrap_or_default()
            .trim();
        match property.as_str() {
            "animation" | "-webkit-animation" => {
                if let Some(shorthand) = ParseAnimationShorthand(&declaration.value) {
                    result = shorthand;
                    found = true;
                }
            }
            "animation-name" | "-webkit-animation-name" => {
                result.name = if first.eq_ignore_ascii_case("none") {
                    String::new()
                } else {
                    first.to_owned()
                };
                found = true;
            }
            "animation-duration" | "-webkit-animation-duration" => {
                if let Some(seconds) = Seconds(first) {
                    result.duration = seconds.max(0.0);
                    found = true;
                }
            }
            "animation-delay" | "-webkit-animation-delay" => {
                if let Some(seconds) = Seconds(first) {
                    result.delay = seconds;
                    found = true;
                }
            }
            "animation-iteration-count" | "-webkit-animation-iteration-count" => {
                if first.eq_ignore_ascii_case("infinite") {
                    result.iterations = f64::INFINITY;
                    found = true;
                } else if let Ok(iterations) = first.parse::<f64>() {
                    result.iterations = iterations.max(0.0);
                    found = true;
                }
            }
            "animation-timing-function" | "-webkit-animation-timing-function" => {
                if !first.is_empty() {
                    result.easing = first.to_ascii_lowercase();
                    found = true;
                }
            }
            _ => {}
        }
    }
    (found && !result.name.is_empty() && result.duration > 0.0 && result.iterations > 0.0)
        .then_some(result)
}

fn KeyframeOffset(value: &str) -> Option<f64> {
    let value = value.trim().to_ascii_lowercase();
    match value.as_str() {
        "from" => Some(0.0),
        "to" => Some(1.0),
        _ => value
            .strip_suffix('%')
            .and_then(|percent| percent.trim().parse::<f64>().ok())
            .map(|percent| (percent / 100.0).clamp(0.0, 1.0)),
    }
}

fn ExpandKeyframes(rule: &CSSKeyframesRule) -> Vec<TimedKeyframe> {
    let mut result = Vec::new();
    for keyframe in &rule.keyframes {
        for key in keyframe.key_text.split(',') {
            if let Some(offset) = KeyframeOffset(key) {
                result.push(TimedKeyframe {
                    offset,
                    declarations: keyframe.declarations.clone(),
                });
            }
        }
    }
    result.sort_by(|a, b| a.offset.total_cmp(&b.offset));
    result
}

// Chromium SVGImageForContainer supplies the container viewport, DPR and color scheme.
fn ImageMediaData(container: &ContainerKey, prefers_reduced_motion: bool) -> MediaValuesCachedData {
    let width = container.width as f64;
    let height = container.height as f64;
    MediaValuesCachedData {
        viewport_width: width,
        viewport_height: height,
        small_viewport_width: width,
        small_viewport_height: height,
        large_viewport_width: width,
        large_viewport_height: height,
        dynamic_viewport_width: width,
        dynamic_viewport_height: height,
        device_width: container.width as i32,
        device_height: container.height as i32,
        // DrawInfo zoom scales the outer image draw. It does not change the
        // isolated LocalFrame's page zoom or media-query coordinate system.
        device_pixel_ratio: container.device_pixel_ratio() as f32,
        layout_zoom_factor: 1.0,
        media_type: foundation::String::from("screen"),
        preferred_color_scheme: PreferredScheme(container.preferred_color_scheme),
        prefers_reduced_motion,
        scripting: style::media_queries::scripting::Scripting::kNone,
        ..Default::default()
    }
}

fn CollectAnimations(
    document: &PersistentDocument,
    environment: &MediaValuesCached,
) -> io::Result<Vec<CSSImageAnimation>> {
    let mut definitions = HashMap::new();
    let mut keyframe_rule_count = 0;
    for sheet in document.ActiveStyleSheets() {
        for rule in &sheet.keyframes {
            keyframe_rule_count += 1;
            if rule
                .media_conditions
                .iter()
                .all(|condition| MediaQueryEvaluator::new(environment).Eval(&ParseMediaQuerySet(condition)))
            {
                definitions.insert(rule.name.clone(), ExpandKeyframes(rule));
            }
        }
    }
    if std::env::var_os("BROWSER_PROFILE_INPUT").is_some() && keyframe_rule_count != 0 {
        eprintln!(
            "svg-animation-profile keyframes={} definitions={}",
            keyframe_rule_count,
            definitions.len()
        );
    }
    if definitions.is_empty() {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    let mut selector_service = style::selector_document::SelectorDocumentState::default();
    let mut effect_id = 1;
    for index in 0..document.NodeCount() {
        if document.Node(index).Type() != dom::persistent_document::DOMNodeType::kElement {
            continue;
        }
        let mut declarations = Vec::new();
        for sheet in document.ActiveStyleSheets() {
            for rule in &sheet.rules {
                if !rule.media_conditions.iter().all(|condition| {
                    MediaQueryEvaluator::new(environment).Eval(&ParseMediaQuerySet(condition))
                }) || !selector_service
                    .Matches(document, index, &rule.selector_text)
                    .map_err(|error| {
                        io::Error::new(
                            io::ErrorKind::Unsupported,
                            format!("SVG animation selector: {error:?}"),
                        )
                    })?
                {
                    continue;
                }
                declarations.extend(rule.declarations.iter().map(|item| CSSDeclaration {
                    property: item.property.to_string(),
                    value: item.value.to_string(),
                    important: item.important,
                }));
            }
        }
        // Inline declarations participate in the same cascade as author
        // rules. SVG illustrations commonly attach their animation shorthand
        // directly to a group, so omitting this source leaves the element at
        // its pre-animation (often hidden) base style forever.
        if let Some(attribute) = document.Node(index).FindAttribute("style") {
            declarations.extend(style::ParseCSSDeclarationList(&attribute.value));
        }
        let Some(animation) = ParseAnimationDeclarations(&declarations) else {
            continue;
        };
        let Some(keyframes) = definitions
            .get(&animation.name)
            .filter(|frames| !frames.is_empty())
        else {
            continue;
        };
        result.push(CSSImageAnimation {
            node_id: document.Node(index).Id(),
            effect_id,
            duration: animation.duration,
            delay: animation.delay,
            iterations: animation.iterations,
            easing: animation.easing,
            keyframes: keyframes.clone(),
        });
        effect_id += 1;
    }
    if std::env::var_os("BROWSER_PROFILE_INPUT").is_some() && keyframe_rule_count != 0 {
        eprintln!("svg-animation-profile targets={}", result.len());
    }
    Ok(result)
}

fn Cubic(t: f64, a: f64, b: f64) -> f64 {
    3.0 * (1.0 - t) * (1.0 - t) * t * a + 3.0 * (1.0 - t) * t * t * b + t * t * t
}

fn Ease(value: f64, easing: &str) -> f64 {
    let points = match easing {
        "ease" => Some((0.25, 0.1, 0.25, 1.0)),
        "ease-in" => Some((0.42, 0.0, 1.0, 1.0)),
        "ease-out" => Some((0.0, 0.0, 0.58, 1.0)),
        "ease-in-out" => Some((0.42, 0.0, 0.58, 1.0)),
        "step-start" => return 1.0,
        "step-end" => return if value < 1.0 { 0.0 } else { 1.0 },
        _ => None,
    };
    let Some((x1, y1, x2, y2)) = points else {
        return value;
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let middle = (low + high) * 0.5;
        if Cubic(middle, x1, x2) < value {
            low = middle;
        } else {
            high = middle;
        }
    }
    Cubic((low + high) * 0.5, y1, y2)
}

fn NumericParts(value: &str) -> (Vec<f64>, Vec<String>) {
    let bytes = value.as_bytes();
    let mut numbers = Vec::new();
    let mut parts = Vec::new();
    let mut cursor = 0;
    let mut text = 0;
    while cursor < bytes.len() {
        let start = cursor;
        if matches!(bytes[cursor], b'+' | b'-') {
            cursor += 1;
        }
        let digits = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'.' {
            cursor += 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
        }
        if cursor > digits && value[start..cursor].parse::<f64>().is_ok() {
            parts.push(value[text..start].to_owned());
            numbers.push(value[start..cursor].parse().unwrap());
            text = cursor;
        } else {
            cursor = start + 1;
        }
    }
    parts.push(value[text..].to_owned());
    (numbers, parts)
}

fn CanonicalPart(value: &str) -> String {
    value.replace("px", "").replace("deg", "")
}

fn Interpolate(a: &str, b: &str, progress: f64) -> String {
    if a == b {
        return a.to_owned();
    }
    let (an, ap) = NumericParts(a);
    let (bn, bp) = NumericParts(b);
    if an.len() != bn.len()
        || an.is_empty()
        || ap.len() != bp.len()
        || !ap
            .iter()
            .zip(&bp)
            .all(|(a, b)| CanonicalPart(a) == CanonicalPart(b))
    {
        return if progress < 0.5 { a } else { b }.to_owned();
    }
    let mut result = String::new();
    for index in 0..an.len() {
        result.push_str(&bp[index]);
        result.push_str(&format!(
            "{:.6}",
            an[index] + (bn[index] - an[index]) * progress
        ));
    }
    result.push_str(bp.last().unwrap());
    result
}

fn SampleAnimation(animation: &CSSImageAnimation, elapsed: f64) -> Vec<CSSDeclaration> {
    let active = elapsed - animation.delay;
    if active < 0.0 {
        return Vec::new();
    }
    if animation.iterations.is_finite() && active >= animation.duration * animation.iterations {
        return Vec::new();
    }
    let progress = Ease(
        (active % animation.duration) / animation.duration,
        &animation.easing,
    );
    let mut properties: BTreeMap<String, Vec<(f64, String, bool)>> = BTreeMap::new();
    for frame in &animation.keyframes {
        for declaration in &frame.declarations {
            properties
                .entry(declaration.property.clone())
                .or_default()
                .push((
                    frame.offset,
                    declaration.value.clone(),
                    declaration.important,
                ));
        }
    }
    properties
        .into_iter()
        .filter_map(|(property, mut values)| {
            values.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut left = &values[0];
            let mut right = values.last().unwrap();
            for pair in values.windows(2) {
                if progress >= pair[0].0 && progress <= pair[1].0 {
                    left = &pair[0];
                    right = &pair[1];
                    break;
                }
            }
            let local = if right.0 == left.0 {
                1.0
            } else {
                ((progress - left.0) / (right.0 - left.0)).clamp(0.0, 1.0)
            };
            Some(CSSDeclaration {
                property,
                value: Interpolate(&left.1, &right.1, local),
                important: left.2 || right.2,
            })
        })
        .collect()
}

// cpp: image_decoder/svg_image_decoder.cc:23-29
fn SVGLowerASCII(input: &str) -> String {
    input.to_ascii_lowercase()
}

// cpp: image_decoder/svg_image_decoder.cc:31-36
fn FindSVG(document: &PersistentDocument, _node: usize) -> Option<usize> {
    // IsolatedSVGDocumentHost::RootElement, cc:208-210.
    document
        .DocumentElement()
        .filter(|&root| document.Node(root).IsElement("svg", DOMNamespace::kSVG))
}

// cpp: image_decoder/svg_image_decoder.cc:38-51
fn NumberAttribute(node: &DOMNode, name: &str) -> Option<f64> {
    let attribute = node.FindAttribute(name)?;
    if attribute.value.is_empty() || attribute.value.contains('%') {
        return None;
    }
    let mut bytes = attribute.value.as_bytes().to_vec();
    bytes.push(0);
    let mut end: *mut c_char = std::ptr::null_mut();
    let start = bytes.as_ptr().cast::<c_char>();
    let value = unsafe { strtod(start, &mut end) };
    if end == start.cast_mut() || !value.is_finite() || value <= 0.0 {
        return None;
    }
    while unsafe { *end } != 0 && (unsafe { *end } as u8).is_ascii_whitespace() {
        end = unsafe { end.add(1) };
    }
    if unsafe { *end } != 0 {
        let suffix = unsafe { std::ffi::CStr::from_ptr(end) };
        if suffix.to_bytes() != b"px" {
            return None;
        }
    }
    Some(value)
}

// cpp: image_decoder/svg_image_decoder.cc:53-64
fn ViewBoxSize(node: &DOMNode) -> Option<(f64, f64)> {
    let attribute = node.FindAttribute("viewBox")?;
    let value = attribute.value.replace(',', " ");
    // istringstream's formatted extraction consumes a numeric prefix and
    // leaves the rest for the next extraction; split + parse would reject it.
    let mut bytes = value.into_bytes();
    bytes.push(0);
    let mut cursor = bytes.as_ptr().cast::<c_char>();
    let mut next_number = || {
        while unsafe { *cursor } != 0 && (unsafe { *cursor } as u8).is_ascii_whitespace() {
            cursor = unsafe { cursor.add(1) };
        }
        let mut end = std::ptr::null_mut();
        let number = unsafe { strtod(cursor, &mut end) };
        if end == cursor.cast_mut() {
            return None;
        }
        cursor = end;
        Some(number)
    };
    let _x = next_number()?;
    let _y = next_number()?;
    let width = next_number()?;
    let height = next_number()?;
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some((width, height))
}
