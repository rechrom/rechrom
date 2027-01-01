//! CSSFontFace/RemoteFontFaceSource loading over the canonical FontResource.
//! Chromium css_font_face.cc:242-299, remote_font_face_source.cc, FontFace
//! construction cc164-245,956-1033. Font selection descriptors retain the
//! original CSSValue owners; transport and OTS decode are never duplicated.
use super::*;
use loader::document_loader::font_resource::{FontResource, PendingLinkPreload};
use dom::font_loading::{
    FontFace as DOMFontFace, FontFaceError, FontFaceLoadSource, FontFaceLoadStatus,
    FontLoadingDocument,
};
use weborigin::content_security_policy::{CSPRequestContext, CSPWorld};
use foundation::{AtomicString, String as BlinkString, StringView};
use style_parser::{
    at_rule_descriptors::{AsAtRuleDescriptorID, AtRuleDescriptorID as D},
    css_parser_context::{CSSParserContext, SecureContextMode},
    css_parser_mode::CSSParserMode,
    css_value::CSSValuePayload as V,
    font_face_descriptors::{CompiledFontFaceDescriptors, ParseFontFaceDescriptor},
    css_values::{self as values, FontFaceResource},
};
pub(super) struct FontFaceTransportMetadata {
    pub family: String,
    pub urls: Vec<String>,
    pub weight: font_engine::description::FontSelectionRange,
    pub italic: bool,
    pub font_feature_settings: Vec<font_engine::description::FontFeatureValue>,
    pub unicode_ranges: Vec<font_engine::description::FontUnicodeRange>,
}
#[derive(Clone)]
pub(super) enum FaceSource {
    Local(AtomicString),
    Remote(String),
}
#[derive(Default)]
pub(super) struct FontFetchContext {
    pub(super) pending_fonts: RefCell<Vec<PendingFontFace>>,
    resources: RefCell<HashMap<u64, Rc<FontResource>>>,
    data_factory: RefCell<Option<Arc<font_engine::embedder::FontDataFactory>>>,
    pub(super) local_resolver: RefCell<Option<Rc<dyn Fn(&str) -> io::Result<Option<FontFace>>>>>,
    pub(super) preloads: RefCell<HashMap<u64, (String, Rc<PendingLinkPreload>)>>,
}
pub enum FontFaceSourceInput {
    CSS(BlinkString),
    Binary(Vec<u8>),
}
fn ParserContext(base: &str, secure: bool) -> CSSParserContext {
    CSSParserContext::new(
        values::KURL::FromString(base),
        true,
        None,
        CSSParserMode::kCSSFontFaceRuleMode,
        style_parser::execution_context::Referrer::Empty(),
        false,
        if secure {
            SecureContextMode::kSecureContext
        } else {
            SecureContextMode::kInsecureContext
        },
        None,
        None,
        style_parser::css_resource_fetch_restriction::ResourceFetchRestriction::kNone,
    )
}
fn FirstNumber(value: &values::Value) -> Option<f64> {
    match value.Payload() {
        V::kNumericLiteralClass(n) => Some(n.DoubleValue()),
        V::kValueListClass(list) => list.values.first().and_then(|v| FirstNumber(v)),
        _ => None,
    }
}
fn Metadata(face: &Rc<DOMFontFace>, sources: &[FaceSource]) -> FontFaceTransportMetadata {
    // FontFace::GetFontSelectionCapabilities and CSSFontFace::Ranges, as the
    // FontFaceSet's FontFaceCache selection reads them (dom font_loading).
    let weight = face.SelectionWeight();
    let italic = face.SelectionItalic();
    let ranges = face
        .UnicodeRanges()
        .into_iter()
        .map(|(start, end)| font_engine::description::FontUnicodeRange { start, end })
        .collect();
    let mut features = Vec::new();
    if let Some(value) = face.Descriptor(D::FontFeatureSettings) {
        if let V::kValueListClass(list) = value.Payload() {
            for value in &list.values {
                if let V::kFontFeatureClass(feature) = value.Payload() {
                    if let Some(value) = FirstNumber(&feature.value) {
                        let bytes = feature.tag.Ascii().into_bytes();
                        if bytes.len() == 4 {
                            features.push(font_engine::description::FontFeatureValue {
                                tag: u32::from_be_bytes(bytes.try_into().unwrap()),
                                value: value as u32,
                            });
                        }
                    }
                }
            }
        }
    }
    FontFaceTransportMetadata {
        family: face.Family().Utf8(),
        urls: sources
            .iter()
            .map(|source| match source {
                FaceSource::Remote(url) => url.clone(),
                FaceSource::Local(name) => name.Utf8(),
            })
            .collect(),
        weight,
        italic,
        font_feature_settings: features,
        unicode_ranges: ranges,
    }
}
fn Sources(face: &Rc<DOMFontFace>) -> Vec<FaceSource> {
    let Some(value) = face.Descriptor(D::Src) else {
        return Vec::new();
    };
    let V::kValueListClass(list) = value.Payload() else {
        return Vec::new();
    };
    list.values
        .iter()
        .filter_map(|value| {
            let V::kFontFaceSrcClass(src) = value.Payload() else {
                return None;
            };
            Some(match &src.resource {
                FontFaceResource::Local(name) => FaceSource::Local(AtomicString::from_utf16(
                    &(0..name.length())
                        .map(|i| name.CodeUnitAt(i as u32))
                        .collect::<Vec<_>>(),
                )),
                FontFaceResource::Url(url) => FaceSource::Remote(url.resolved_url.Utf8()),
            })
        })
        .collect()
}
struct LoadSource<'a>(&'a DocumentResourceFetcher);
impl FontFaceLoadSource for LoadSource<'_> {
    fn Load(&self, face: &Rc<DOMFontFace>) {
        self.0.StartFontFace(face);
    }
}
impl DocumentResourceFetcher {
    pub(super) fn FontContext(&self) -> &FontFetchContext {
        self.font_loading.first().expect("web font resources enabled")
    }

    pub fn SetFontFetchSecuritySource(
        &self,
        security: Rc<dyn Fn(&Document) -> Arc<loader::network::fetch_policy::RawFetchSecurityContext>>,
    ) {
        *self.fetch_security.borrow_mut() = Some(security);
    }
    pub fn FontLoadingDocument(&self) -> Rc<FontLoadingDocument> {
        self.document.borrow().GetDocument().FontLoading()
    }
    pub fn SetFontDataFactory(&self, factory: Option<Arc<font_engine::embedder::FontDataFactory>>) {
        if let Some(fonts) = self.font_loading.first() {
            *fonts.data_factory.borrow_mut() = factory;
        }
    }

    fn CreateFromData(
        &self,
        bytes: font_engine::embedder::SharedFontBytes,
    ) -> font_engine::embedder::SharedFontBytes {
        let factory = self.FontContext().data_factory.borrow().clone();
        factory.and_then(|create| create(&bytes)).unwrap_or(bytes)
    }

    pub fn SetLocalFontResolver(&self, resolver: Rc<dyn Fn(&str) -> io::Result<Option<FontFace>>>) {
        if let Some(fonts) = self.font_loading.first() {
            *fonts.local_resolver.borrow_mut() = Some(resolver);
        }
    }
    pub fn CreateFontFace(
        &self,
        family: AtomicString,
        source: FontFaceSourceInput,
        descriptors: &[(D, BlinkString)],
        world: CSPWorld,
    ) -> Rc<DOMFontFace> {
        let (context, parser) = {
            let document = self.document.borrow();
            let document = document.GetDocument();
            (
                document.FontLoading(),
                ParserContext(
                    &self.BaseURL(),
                    document.SecurityContext().IsSecureContext(),
                ),
            )
        };
        let face =
            DOMFontFace::InitializeFromStrings(&context, family, descriptors, world, &parser);
        match source {
            FontFaceSourceInput::CSS(text) => {
                face.InitializeSource(&text, &parser);
                self.RegisterPendingFontFace(face.clone(), false, None);
            }
            FontFaceSourceInput::Binary(bytes) => {
                let result = self
                    .engine.Context()
                    .DecodeFont(bytes)
                    .and_then(|bytes| font_engine::embedder::AcceptDecodedWebFontIn(
                        bytes, self.engine.Context().FontAllocator(),
                    ));
                let mut pending = self.MakePendingFontFace(face.clone(), Vec::new());
                match result {
                    Ok(bytes) => {
                        pending.decoded = Some(self.CreateFromData(bytes));
                        face.SetLoadStatus(FontFaceLoadStatus::Loaded);
                    }
                    Err(error) => face.SetError(Some(FontFaceError {
                        name: "SyntaxError",
                        message: BlinkString::from(format!(
                            "Invalid font data in ArrayBuffer. {}",
                            error
                        )),
                    })),
                }
                self.FontContext().pending_fonts.borrow_mut().push(pending);
            }
        }
        face
    }
    /// `new FontFace(family, source, descriptors)` from script: FontFace::
    /// Create (font_face.cc:141-192) with the FontFaceDescriptors members by
    /// their IDL names (`style`, `weight`, ...), each parsed by
    /// FontFace::SetPropertyFromString in the constructor (font_face.cc:
    /// 260-291). A string source is parsed as `src`; binary data is decoded
    /// synchronously (FontFace::InitCSSFontFace, font_face.cc:996-1019).
    pub fn CreateFontFaceFromIDL(
        &self,
        family: &str,
        source: FontFaceSourceInput,
        descriptors: &[(&str, &str)],
    ) -> Rc<DOMFontFace> {
        let descriptors: Vec<(D, BlinkString)> = descriptors
            .iter()
            .filter_map(|(name, value)| {
                dom::font_loading::FONT_FACE_DESCRIPTORS
                    .iter()
                    .find(|(_, key, _)| key == name)
                    .map(|(id, _, _)| (*id, BlinkString::from(*value)))
            })
            .collect();
        self.CreateFontFace(
            AtomicString::from_str(family),
            source,
            &descriptors,
            CSPWorld::Main,
        )
    }
    /// FontFaceSet::addForBinding / deleteForBinding / clearForBinding
    /// (font_face_set.cc:62-124): after the Document's FontFaceSet changed
    /// its non-CSS-connected faces, FontFaceCache::AddFontFace /
    /// RemoveFontFace and CSSFontSelector::FontFaceInvalidated run in the
    /// same call. A loaded face joins the font engine's FontFaceCache now, a
    /// removed one leaves it, and every connected face is registered for
    /// text demand (an unloaded face loads when layout uses it).
    pub fn FontFaceSetMembershipChanged(&self, host: &dyn DocumentResourceHost) {
        let mut client = super::FontCompletionClient { host };
        for (owner, font) in self.CompleteFontResources() {
            self.FontFaceCacheChanged(owner, font, &mut client);
        }
        self.PrepareFontFaces();
    }
    pub fn ImperativeLoadFontFace(&self, face: &Rc<DOMFontFace>) {
        self.document.borrow().GetDocument().FontLoading();
        face.Load(&LoadSource(self));
    }
    pub fn LoadFontFaceWithCallback(
        &self,
        face: &Rc<DOMFontFace>,
        callback: Rc<dyn dom::font_loading::LoadFontCallback>,
    ) {
        face.LoadWithCallback(&LoadSource(self), callback);
    }
    pub fn LoadFontFaceArray(
        &self,
        faces: Vec<Rc<DOMFontFace>>,
        promise: Rc<dyn dom::font_loading::FontFaceArrayPromise>,
    ) {
        dom::font_loading::LoadFontPromiseResolver::new(faces, promise)
            .LoadFonts(&LoadSource(self));
    }
    pub fn SetFontFaceDescriptor(
        &self,
        face: &Rc<DOMFontFace>,
        name: &str,
        value: &BlinkString,
    ) -> Result<(), FontFaceError> {
        let id = dom::font_loading::FONT_FACE_DESCRIPTORS
            .iter()
            .find(|(_, key, _)| *key == name)
            .map(|(id, _, _)| *id)
            .expect("IDL FontFace descriptor");
        let document = self.document.borrow();
        let parser = ParserContext(
            &self.BaseURL(),
            document.GetDocument().SecurityContext().IsSecureContext(),
        );
        face.SetDescriptorFromString(id, value, &parser)
    }
    fn MakePendingFontFace(
        &self,
        face: Rc<DOMFontFace>,
        sources: Vec<FaceSource>,
    ) -> PendingFontFace {
        PendingFontFace {
            metadata: Metadata(&face, &sources),
            owner: face,
            sources,
            next_url: 0,
            selected: false,
            resource: None,
            decoded: None,
            published: false,
            dirty: true,
            local_face: None,
            compiled: None,
        }
    }
    fn RegisterPendingFontFace(
        &self,
        face: Rc<DOMFontFace>,
        css_connected: bool,
        context: Option<&Rc<FontLoadingDocument>>,
    ) {
        let sources = Sources(&face);
        let pending = self.MakePendingFontFace(face.clone(), sources);
        if css_connected {
            context
                .expect("CSS-connected font face retains its parser Document context")
                .FontFaceSet()
                .AddCSSConnected(face);
        }
        self.FontContext().pending_fonts.borrow_mut().push(pending);
    }
    pub(super) fn QueueCompiledFontFace(
        &self,
        rule: &CSSFontFaceRule,
        base: &str,
    ) -> io::Result<()> {
        let document = self.document.borrow();
        self.QueueCompiledFontFaceInDocument(rule, base, document.GetDocument())
    }
    pub(super) fn QueueCompiledFontFaceInDocument(
        &self,
        rule: &CSSFontFaceRule,
        base: &str,
        document: &Document,
    ) -> io::Result<()> {
        let context = document.FontLoading();
        let compiled = if let Some(compiled) = rule
            .compiled_descriptors
            .as_ref()
            .and_then(|owner| owner.Get::<CompiledFontFaceDescriptors>())
        {
            compiled
        } else {
            // Raw CSSOM/test construction is initial parse input. Production
            // Style sheets always carry the compiled owner above.
            let secure = document.SecurityContext().IsSecureContext();
            let parser = ParserContext(base, secure);
            let mut compiled = Vec::new();
            for declaration in &rule.declarations {
                let id = AsAtRuleDescriptorID(StringView::from(declaration.property.as_str()));
                if let Ok(value) = ParseFontFaceDescriptor(
                    id,
                    &BlinkString::from(declaration.value.as_str()),
                    &parser,
                ) {
                    compiled.push((id, value));
                }
            }
            Rc::new(CompiledFontFaceDescriptors(compiled))
        };
        let Some(face) = DOMFontFace::FromCompiled(&context, &compiled) else {
            return Ok(());
        };
        // CSSFontFaceCache tracks the original style rule identity. The raw
        // CSSOM facade's cloned compiled owner preserves that same identity.
        if self.FontContext().pending_fonts.borrow().iter().any(|pending| {
            pending
                .compiled
                .as_ref()
                .is_some_and(|owner| Rc::ptr_eq(owner, &compiled))
        }) {
            return Ok(());
        }
        self.RegisterPendingFontFace(face.clone(), true, Some(&context));
        self.FontContext().pending_fonts.borrow_mut().last_mut().unwrap().compiled = Some(compiled);
        Ok(())
    }
    fn FontResource(
        &self,
        request: URLRequest,
        world: CSPWorld,
        mode: loader::network::FetchMode,
        credentials: loader::network::FetchCredentialsMode,
    ) -> io::Result<Rc<FontResource>> {
        let document = self.document.borrow();
        self.FontResourceInDocument(
            request,
            world,
            mode,
            credentials,
            document.GetDocument(),
            loader::fetch::ResourceLoadEventPolicy::Regular,
        )
    }
    fn FontResourceInDocument(
        &self,
        mut request: URLRequest,
        world: CSPWorld,
        mode: loader::network::FetchMode,
        credentials: loader::network::FetchCredentialsMode,
        document: &Document,
        policy: loader::fetch::ResourceLoadEventPolicy,
    ) -> io::Result<Rc<FontResource>> {
        let origin = loader::fetch::DocumentRequestOrigin(document);
        let security = self.fetch_security.borrow().clone().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "font fetch requires the canonical frame security owner",
            )
        })?;
        let security = security(document);
        self.ConfigureSubresourceNetworkRequest(
            &mut request,
            security,
            mode,
            credentials,
            CSPRequestContext::Font,
            origin,
            world,
        )
        .map_err(io::Error::other)?;
        let loader = self.engine.StartWithLoadEventPolicy(request, policy);
        let identity = loader.Identity();
        if let Some(resource) = self.FontContext().resources.borrow().get(&identity).cloned() {
            return Ok(resource);
        }
        let resource = FontResource::new(self.engine.clone(), loader, &document.FontLoading());
        self.FontContext()
            .resources
            .borrow_mut()
            .insert(identity, resource.clone());
        Ok(resource)
    }
    fn StartFontFace(&self, owner: &Rc<DOMFontFace>) {
        if owner.LoadStatus() == FontFaceLoadStatus::Unloaded {
            owner.SetLoadStatus(FontFaceLoadStatus::Loading);
            let set = owner
                .Context()
                .expect("original font document")
                .FontFaceSet();
            if set.Has(owner) {
                set.BeginFontLoading(owner.clone());
            }
        }
        let index = self.FontContext().pending_fonts
            .borrow()
            .iter()
            .position(|pending| Rc::ptr_eq(&pending.owner, owner));
        let Some(index) = index else {
            owner.SetError(None);
            return;
        };
        self.FontContext().pending_fonts.borrow_mut()[index].selected = true;
        self.StartFontAt(index);
    }
    pub(super) fn StartFontAt(&self, index: usize) {
        loop {
            let (owner, source) = {
                let pending = self.FontContext().pending_fonts.borrow();
                let face = &pending[index];
                if !face.selected
                    || face.resource.is_some()
                    || matches!(
                        face.owner.LoadStatus(),
                        FontFaceLoadStatus::Loaded | FontFaceLoadStatus::Error
                    )
                {
                    return;
                }
                (face.owner.clone(), face.sources.get(face.next_url).cloned())
            };
            if owner.LoadStatus() == FontFaceLoadStatus::Unloaded {
                owner.SetLoadStatus(FontFaceLoadStatus::Loading);
                let set = owner
                    .Context()
                    .expect("original font document")
                    .FontFaceSet();
                if set.Has(&owner) {
                    set.BeginFontLoading(owner.clone());
                }
            }
            let Some(source) = source else {
                owner.SetError(None);
                return;
            };
            match source {
                FaceSource::Remote(url) => {
                    match self.FontResource(
                        URLRequest {
                            url,
                            destination: RequestDestination::kFont,
                            ..Default::default()
                        },
                        owner.World(),
                        loader::network::FetchMode::Cors,
                        loader::network::FetchCredentialsMode::SameOrigin,
                    ) {
                        Ok(resource) => {
                            resource.RequestDecode();
                            let ready = resource.Decoded();
                            self.FontContext().pending_fonts.borrow_mut()[index].resource = Some(resource);
                            if let Some(result) = ready {
                                self.FinishFontAt(index, result);
                            }
                            return;
                        }
                        Err(_) => self.FontContext().pending_fonts.borrow_mut()[index].next_url += 1,
                    }
                }
                FaceSource::Local(name) => {
                    // CSSFontFace::Load (core/css/css_font_face.cc) skips a
                    // source that is not valid; LocalFontFaceSource::IsValid
                    // (local_font_face_source.cc) is false whenever the
                    // unique-name lookup finds no face, so an unavailable
                    // local() never fails the FontFace: the next source loads.
                    // A host without a local-font lookup finds none.
                    let resolver = self.FontContext().local_resolver.borrow().clone();
                    let found = resolver
                        .and_then(|resolver| resolver(&name.Utf8()).ok().flatten());
                    match found {
                        Some(font) => {
                            {
                                let mut pending = self.FontContext().pending_fonts.borrow_mut();
                                pending[index].decoded = Some(font.bytes.clone());
                                pending[index].local_face = Some(font);
                            }
                            owner.SetLoadStatus(FontFaceLoadStatus::Loaded);
                            return;
                        }
                        None => self.FontContext().pending_fonts.borrow_mut()[index].next_url += 1,
                    }
                }
            }
        }
    }
    pub(super) fn FinishFontAt(
        &self,
        index: usize,
        result: Result<font_engine::embedder::SharedFontBytes, String>,
    ) {
        let result = result.map(|bytes| self.CreateFromData(bytes));
        let owner = {
            let mut pending = self.FontContext().pending_fonts.borrow_mut();
            let face = &mut pending[index];
            face.resource = None;
            face.next_url += 1;
            match result {
                Ok(bytes) => {
                    face.decoded = Some(bytes);
                    Some(face.owner.clone())
                }
                Err(_) => None,
            }
        };
        if let Some(owner) = owner {
            owner.SetLoadStatus(FontFaceLoadStatus::Loaded);
        } else {
            let terminal = {
                let pending = self.FontContext().pending_fonts.borrow();
                let face = &pending[index];
                (face.next_url == face.sources.len()).then(|| face.owner.clone())
            };
            if let Some(owner) = terminal {
                owner.SetError(None);
            }
        }
    }
    /// FontFaceCache::Add / Remove (core/css/font_face_cache.cc:46-65,
    /// 96-131) -> CSSFontSelector::FontFaceInvalidated
    /// (core/css/css_font_selector.cc:158-160) -> StyleEngine::FontsNeedUpdate
    /// (core/css/style_engine.cc:1373-1385), for one face whose connected
    /// or loaded state changed. The document's FontFaceCache is the font
    /// engine's rule set; its resolved catalog is what Style and Layout read.
    pub(super) fn FontFaceCacheChanged(
        &self,
        owner: u64,
        font: Option<FontFace>,
        client: &mut dyn DocumentResourceFetcherClient,
    ) {
        let handle = self.font_engine.borrow().clone();
        if let Some(engine) = handle {
            // FontFaceCache::Add / Remove (core/css/font_face_cache.cc:46-65,
            // 96-131): a loaded face replaces its owner's rule, None removes it.
            engine.with_mut(|engine| {
                use font_engine::mutation::{FontFaceState, FontMutation, FontRule};
                let mutation = match font {
                    Some(font) => FontMutation::UpsertRule(FontRule {
                        id: owner,
                        family: font.family.clone(),
                        state: FontFaceState::Ready(font),
                    }),
                    None => FontMutation::RemoveRule(owner),
                };
                engine.Apply(mutation).expect("source FontFaceCache mutation");
            });
        }
        let invalidation = self.document.borrow_mut().FontsNeedUpdate();
        client.Host().InvalidateLifecycle(invalidation);
    }
    pub fn FontFaceMembershipChanged(&self, face: &Rc<DOMFontFace>) {
        let mut pending = self.FontContext().pending_fonts.borrow_mut();
        if let Some(pending) = pending
            .iter_mut()
            .find(|pending| Rc::ptr_eq(&pending.owner, face))
        {
            pending.metadata = Metadata(face, &pending.sources);
            pending.dirty = true;
        }
    }
}

impl DocumentResourceFetcher {
    pub(super) fn FontResourcesSnapshot(&self) -> Vec<Rc<FontResource>> {
        self.FontContext()
            .resources
            .borrow()
            .values()
            .cloned()
            .collect()
    }
    /// Returns the FontFaceCache changes, in face order, for the caller to
    /// apply once no pending-face borrow is held.
    pub(super) fn CompleteFontResources(&self) -> Vec<(u64, Option<FontFace>)> {
        let mut changes = Vec::new();
        let results = self.FontContext().pending_fonts
            .borrow()
            .iter()
            .enumerate()
            .filter_map(|(index, face)| {
                face.resource
                    .as_ref()
                    .and_then(|resource| resource.Decoded())
                    .map(|result| (index, result))
            })
            .collect::<Vec<_>>();
        for (index, result) in results {
            self.FinishFontAt(index, result);
        }
        let set = self.FontLoadingDocument().FontFaceSet();
        let mut pending = self.FontContext().pending_fonts.borrow_mut();
        for face in pending.iter_mut() {
            let connected = set.Has(&face.owner);
            if !connected && face.published {
                changes.push((face.owner.Owner().0, None));
                face.published = false;
            }
            if !connected || (face.published && !face.dirty) {
                continue;
            }
            let Some(bytes) = face.decoded.clone() else {
                continue;
            };
            changes.push((
                face.owner.Owner().0,
                Some(FontFace {
                    family: face.metadata.family.clone(),
                    weight: face.metadata.weight.minimum.ToFloat() as f64,
                    weight_range: (!face.metadata.weight.IsRangeSetFromAuto())
                        .then_some(face.metadata.weight),
                    italic: face.metadata.italic,
                    bytes,
                    font_feature_settings: face.metadata.font_feature_settings.clone(),
                    unicode_ranges: face.metadata.unicode_ranges.clone(),
                    // A local source belongs to this CSS family only, even
                    // when its platform face is eligible for general fallback.
                    fallback_role: font_engine::description::FontFallbackRole::kFamilyOnly,
                    // local() keeps the provider's exact TTC index,
                    // variation coordinates and opened immutable bytes.
                    ..face.local_face.clone().unwrap_or_default()
                }),
            ));
            face.published = true;
            face.dirty = false;
        }
        changes
    }
}

impl DocumentResourceFetcher {
    /// LinkLoader::LoadLink cc111-143; PreloadHelper::PreloadIfNeeded
    /// cc430-598. Called per original DOM producer, including parser insertion
    /// before the following token can insert body or execute a script.
    pub fn ProcessFontPreloadMutations(&self, document: &Document) {
        use dom::font_preload::FontPreloadReason;
        for params in document.TakeLinkPreloads() {
            // LinkLoader::LoadLink runs PreloadHelper::ModulePreloadIfNeeded
            // for the same link transition (link_loader.cc), parser-inserted
            // or script-inserted alike.
            self.ModulePreloadIfNeeded(document, &params);
            if !WEB_FONT_RESOURCES {
                continue;
            }
            let previous = self.FontContext().preloads.borrow_mut().remove(&params.node);
            let is_font = params.active
                && params
                    .rel
                    .split_ascii_whitespace()
                    .any(|rel| rel.eq_ignore_ascii_case("preload"))
                && !params
                    .rel
                    .split_ascii_whitespace()
                    .any(|rel| rel.eq_ignore_ascii_case("expect"))
                && params.as_.eq_ignore_ascii_case("font");
            if !is_font {
                if let Some((_, previous)) = previous {
                    previous.Dispose();
                }
                continue;
            }
            let context = document.FontLoading();
            let pending = match previous {
                Some((_, previous))
                    if params.reason == FontPreloadReason::MediaChange
                        && previous.MatchesMedia() =>
                {
                    previous
                }
                previous => {
                    if let Some((_, previous)) = previous {
                        previous.Dispose();
                    }
                    let original = Rc::downgrade(&context);
                    let node = params.node;
                    PendingLinkPreload::new(
                        document.GetRenderBlockingResourceManager(),
                        Rc::new(move |loaded| {
                            if let Some(original) = original
                                .upgrade()
                                .filter(|context| context.HasExecutionContext())
                            {
                                original.Push(
                                    dom::font_loading::FontLoadingEffect::LinkPreloadEvent {
                                        node,
                                        loaded,
                                    },
                                );
                            }
                        }),
                    )
                }
            };
            let key = params.href.clone().unwrap_or_default();
            self.FontContext()
                .preloads
                .borrow_mut()
                .insert(params.node, (key, pending.clone()));
            let Some(url) = params.href else {
                context.Push(dom::font_loading::FontLoadingEffect::ConsoleWarning(
                    "<link rel=preload> has an invalid `href` value".into(),
                ));
                continue;
            };
            let matches = self.PreloadMediaMatches(&params.media);
            if params.reason == FontPreloadReason::MediaChange {
                if !matches {
                    pending.Dispose();
                } else if pending.MatchesMedia() {
                    continue;
                }
            }
            pending.SetMatchesMedia(matches);
            if !matches {
                continue;
            }
            let supported_type = params.type_.is_empty()
                || params.type_.split_once('/').is_some_and(|(kind, subtype)| {
                    kind.eq_ignore_ascii_case("font")
                        && ["woff", "woff2", "otf", "ttf", "sfnt"]
                            .iter()
                            .any(|known| subtype.eq_ignore_ascii_case(known))
                });
            if !supported_type {
                context.Push(dom::font_loading::FontLoadingEffect::ConsoleWarning(
                    "<link rel=preload> has an unsupported `type` value".into(),
                ));
                continue;
            }
            pending.SetIntegrity(params.integrity.clone());
            pending.RegisterRenderBlocking(params.has_body);
            let (mode, credentials) = match params.cross_origin.as_deref() {
                None => (
                    loader::network::FetchMode::NoCors,
                    loader::network::FetchCredentialsMode::Include,
                ),
                Some(value) if value.eq_ignore_ascii_case("use-credentials") => (
                    loader::network::FetchMode::Cors,
                    loader::network::FetchCredentialsMode::Include,
                ),
                Some(_) => (
                    loader::network::FetchMode::Cors,
                    loader::network::FetchCredentialsMode::SameOrigin,
                ),
            };
            let request = URLRequest {
                url,
                referrer_policy: ReferrerPolicy::FromLegacyAttribute(&params.referrer_policy),
                destination: RequestDestination::kFont,
                ..Default::default()
            };
            // Source registers before StartPreload. A blocked/null resource
            // retains its exact token until dispose or the manager timeout.
            match self.FontResourceInDocument(
                request,
                CSPWorld::Main,
                mode,
                credentials,
                document,
                loader::fetch::ResourceLoadEventPolicy::LinkPreload,
            ) {
                Ok(resource) => pending.AddResource(resource),
                Err(error) => context.Push(dom::font_loading::FontLoadingEffect::ConsoleWarning(
                    error.to_string(),
                )),
            }
        }
    }
}
