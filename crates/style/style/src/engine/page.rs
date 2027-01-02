// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The document lends the current page cascade its existing style owners.
use super::*;
use ::resolver::style_cascade::StyleCascadeInputs;
use ::resolver::style_resolver::{
    InitialStyleForDocument, PageStyleRequest, ScopedRuleCollectionCache,
};
use layout_style::style::counter_style::CounterStyle;
use layout_style::style::page_style::{IPageStyleResolver, PageMarginSlot, PageMarginsStyle};

impl DocumentStyleEngine {
    pub(super) fn BindPrintPageStyles<'a>(
        &'a mut self,
        document: &'a StyleDocument,
    ) -> Option<Box<dyn IPageStyleResolver + 'a>> {
        assert!(!self.detached && self.document == document.Query(document.Root()).DocumentInfo().handle);
        let root = document.DocumentElement()?;
        let parent = document
            .Query(root).style?
            .computed_style_owner
            .clone();
        // As for uncached scrollbar parts, resolve against the active
        // RuleSet owners. A CSSOM edit can invalidate the previous bundle
        // without changing any ordinary element's matched declarations.
        let active = self.active_sheets.clone();
        let scopes = self.active_sheet_scopes.clone();
        let media = self.media_values.clone();
        let rules = self
            .ActiveResolverRuleSets(document, &media, &active, &scopes)
            .expect("page styles require the active document rule sets");
        // html.css provides alignment but generates no margin content.
        // Collect candidate slots once per update. Resolve only those
        // slots, including the UA rules, when a page is accepted.
        let mut has_pages = false;
        let mut slots = Vec::new();
        for sheet in rules.author.iter() {
            if sheet.tree_scope_root.unwrap_or(document.Root()) != document.Root() {
                continue;
            }
            for rule in sheet.rule_set.PageRules() {
                has_pages = true;
                for child in rule.value.ChildRules() {
                    let crate::style_rule::StyleRuleBase::PageMargin(margin) = child.as_ref()
                    else {
                        continue;
                    };
                    if let Some(slot) = ::resolver::style_resolver::PageMarginSlotFor(margin.ID()) {
                        if !slots.contains(&slot) {
                            slots.push(slot);
                        }
                    }
                }
            }
        }
        if !has_pages {
            return None;
        }
        let cache = self
            .retained_rule_collections
            .get_or_insert_with(|| Rc::new(ScopedRuleCollectionCache::default()));
        Some(Box::new(PrintPageStyles {
            tracing: &self.tracing,
            document,
            root,
            parent,
            rules,
            cache,
            slots,
            image_sources: std::cell::RefCell::default(),
            resolver: self.resolver.as_ref(),
            fonts: &self.font_selector,
            registry: &self.property_registry,
            functions: self
                .global_style_inputs
                .as_ref()
                .and_then(|inputs| inputs.function_registry.first().map(Rc::as_ref)),
            custom: self.custom_properties.get(&root).map(Rc::as_ref),
            media: media.ForPageBox(),
            colors: self.color_scheme_settings,
            system_colors: self.system_colors,
            links: &self.text_link_colors,
        }))
    }
}

// This is an input to the selected resolver, scoped to one call. It has
// no reference to the StyleEngine or its lifecycle and never mutates DOM.
struct PrintPageStyles<'a> {
    tracing: &'a Option<Rc<dyn trace_event::ITracingProvider>>,
    document: &'a StyleDocument,
    root: usize,
    parent: Persistent<ComputedStyle>,
    rules: Rc<ResolverRuleSets>,
    cache: &'a Rc<ScopedRuleCollectionCache>,
    slots: Vec<PageMarginSlot>,
    image_sources: std::cell::RefCell<Vec<String>>,
    resolver: &'a dyn IStyleResolverEngine,
    fonts: &'a crate::css_font_selector::CSSFontSelector,
    registry: &'a crate::property_registry::PropertyRegistry,
    functions: Option<&'a crate::parsed_style_sheet::ScopedFunctionRuleMap>,
    custom: Option<&'a CustomProperties>,
    media: MediaValuesCachedData,
    colors: style_builder::ColorSchemeSettings,
    system_colors: ::resolver::layout_theme::SystemColorContext,
    links: &'a TextLinkColors,
}

impl IPageStyleResolver for PrintPageStyles<'_> {
    // Blink core/css/resolver/style_resolver.cc:2182-2270. The page
    // inherits from the root. The host has zero default page margins.
    fn StyleForPage(&self, index: usize, name: &AtomicString) -> Persistent<ComputedStyle> {
        trace_event::with_provider(self.tracing.clone(), || self.Resolve(index, name, &self.parent, None))
    }

    // core/css/style_engine.cc:4765-4789. @page uses the document scope.
    fn FindCounterStyle(&self, name: &AtomicString) -> Option<Persistent<CounterStyle>> {
        self.cache.FindDocumentCounterStyle(&self.rules.author, self.document.Root(), name)
    }

    fn TakePageImageSources(&mut self) -> Vec<String> {
        std::mem::take(self.image_sources.get_mut())
    }

    // Blink style_resolver.cc:2272-2336. Margin boxes inherit the
    // accepted page style. Rem and viewport lengths retain their bases.
    fn StyleForPageMargins(
        &self,
        index: usize,
        name: &AtomicString,
        page: &Persistent<ComputedStyle>,
    ) -> PageMarginsStyle {
        let mut margins = PageMarginsStyle::default();
        for &slot in &self.slots {
            let style = trace_event::with_provider(self.tracing.clone(), || self.Resolve(index, name, page, Some(slot)));
            // Blink style_resolver.cc:2333, element_style_resources.cc:429-441.
            // Resolve only selected content. Repeated pages and the total-page
            // pass share one request for each resolved URL.
            let mut content = unsafe { &*style.Get() }.GetContentData();
            while let Some(pointer) = content {
                let item = unsafe { &*pointer };
                content = item.Next();
                if item.IsImage() {
                    let image = unsafe { &*pointer.cast::<ImageContentData>() }.GetImage();
                    if let Some(fetched) = unsafe { image.as_ref() }.and_then(FetchedImage) {
                        let url = fetched.SourceURL();
                        let mut sources = self.image_sources.borrow_mut();
                        if !url.is_empty() && !sources.iter().any(|s| s == url) {
                            sources.push(url.to_owned());
                        }
                    }
                }
            }
            margins.Set(slot, style);
        }
        margins
    }
}

impl PrintPageStyles<'_> {
    fn Resolve(
        &self,
        index: usize,
        name: &AtomicString,
        parent: &Persistent<ComputedStyle>,
        margin: Option<PageMarginSlot>,
    ) -> Persistent<ComputedStyle> {
        let environment = CascadeEnvironment::new(None, &self.media);
        let source = PersistentAttributeSource::new(
            self.document,
            self.root,
            self.document.Query(self.root).node.Namespace() == DOMNamespace::kHTML,
        );
        let state = AttributeResolutionState::new();
        let attributes = AttributeResolver::new(&source, &state, false);
        let images = crate::resolver::element_style_resources::ElementStyleResources::new(
            self.document,
            self.root,
        );
        let inputs = StyleCascadeInputs {
            document: Some(self.document),
            media: self.media.clone(),
            base: InitialStyleForDocument(&self.media, self.colors),
            parent: Some(parent.clone()),
            root_style: Some(self.parent.clone()),
            match_result: MatchResult::default(),
            root_font_size: unsafe { &*self.parent.Get() }
                .GetFontDescription()
                .ComputedSize(),
            color_scheme_settings: self.colors,
            system_colors: self.system_colors,
            text_link_text_color: self.links.text_link_text_color,
            link_color: self.links.link_color,
            visited_link_color: self.links.visited_link_color,
            active_link_color: self.links.active_link_color,
            is_document_element: false,
            pseudo_id: PseudoId::kPseudoIdNone,
            originating_style: None,
            subject_node: Some(self.root),
            container_runtime: None,
            custom_properties: None,
            parent_custom_properties: self.custom,
            substitution_context: SubstitutionContext {
                environment: Some(&environment),
                attributes: Some(&attributes),
            },
            image_resolver: Some(&images),
            property_registry: Some(self.registry),
            function_registry: self.functions,
            animations: None,
            transitions: None,
            font_metrics: self.fonts.Resolver(),
        };
        let mut request = PageStyleRequest::new(
            index,
            name,
            inputs,
            &self.rules.html_user_agent,
            &self.rules.author,
            Some(self.cache),
        );
        request.margin = margin;
        self.resolver
            .ResolvePageStyle(request)
            .expect("page cascade failed")
    }
}
