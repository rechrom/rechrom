// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! serialization.cc:783–949. A private inert Document owns the staging tree;
//! the embedding lends only its Style/Layout lifecycle, never another Page.
use super::{FragmentError, InteractionDocument};
use std::{cell::RefCell, rc::Rc};
use dom::{persistent_document::DOMNamespace, Document, DOM};
use html_parser::{markup_fragment, parser::parser_content_policy::ParserContentPolicy};
use interaction::embedder::{
    components::{IMarkupExportEngine, MarkupNodeContext, MarkupRangeContext, MarkupRangeSource},
    editing::{
        CreateMarkupOptions, MarkupSanitizationHost, MarkupSanitizationLifecycle, ResolveUrls,
        SerializationError,
    },
};

/// CreateStagingDocumentForMarkupSanitization. This Document starts at an opaque
/// about:blank origin and never inherits the live target's URL/security context.
/// Fragment tokenization uses the enabled scripting flag separately from the
/// disabled execution setting, as the source nonordinary frame does.
fn CreateStagingDocumentForMarkupSanitization() -> DOM {
    let mut document = html_parser::html_parser::ParseHTML(
        "<!doctype html><html><head></head><body></body></html>",
    );
    let native = document.GetDocumentMut();
    native.SetDocumentURL("about:blank".into());
    native.SetIsForMarkupSanitization();
    native.SetScriptingEnabled(false);
    native.BindDOMWindow();
    native.SetLifecycleActive(true);
    document
}
/// A canonical inert staging Document: the parser and style lifecycle leaves
/// of serialization.cc's stabilization loop.
struct StagingDocument<'a> {
    exporter: &'a dyn IMarkupExportEngine,
    document: Rc<RefCell<DOM>>,
    lifecycle: Box<dyn MarkupSanitizationLifecycle>,
}
impl Drop for StagingDocument<'_> {
    fn drop(&mut self) {
        self.lifecycle.Shutdown();
        let mut document = self.document.borrow_mut();
        document.GetDocumentMut().UnbindDOMWindow();
        document.GetDocument().SetLifecycleActive(false);
    }
}
fn ContainsStyleElements(document: &Document, node: usize) -> bool {
    document.Node(node).IsStyleElement()
        || document
            .Node(node)
            .Children()
            .iter()
            .any(|child| ContainsStyleElements(document, *child))
}
/// SVGURLReferenceResolver::IsLocal plus serialization.cc:835–852. The return
/// value intentionally reports any <use>, including a retained local reference.
fn StripSvgUseNonLocalHrefs(document: &mut Document, node: usize) -> bool {
    let element = document.Node(node);
    if element.Namespace() == DOMNamespace::kSVG && element.Name() == "use" {
        let href = element
            .Attributes()
            .iter()
            .find(|attribute| attribute.local_name == "href" && attribute.namespace_uri.is_empty())
            .or_else(|| {
                element.Attributes().iter().find(|attribute| {
                    attribute.local_name == "href"
                        && attribute.namespace_uri == "http://www.w3.org/1999/xlink"
                })
            })
            .map_or("", |attribute| attribute.value.as_str());
        let absolute = document.CompleteURLValue(href);
        let absolute = absolute.AsStr();
        let local = href.starts_with('#')
            || absolute.split('#').next() == document.DocumentURL().split('#').next();
        if !local
            || absolute
                .split(':')
                .next()
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("data"))
        {
            document.Remove(node);
        }
        return true;
    }
    // Only the sibling indices are retained across removal; no copied tree.
    let mut child = document.Node(node).Children().first().copied();
    let mut found = false;
    while let Some(current) = child {
        let siblings = document.Node(node).Children();
        let position = siblings
            .iter()
            .position(|index| *index == current)
            .expect("current child");
        child = siblings.get(position + 1).copied();
        found |= StripSvgUseNonLocalHrefs(document, current);
    }
    found
}
impl StagingDocument<'_> {
    fn ParseWithContext(
        &mut self,
        markup: &[u16],
        start: usize,
        end: usize,
    ) -> Result<usize, FragmentError> {
        markup_fragment::CreateFragmentFromMarkupWithContext(
            self.document.borrow_mut().GetDocumentMut(),
            markup,
            start,
            end,
            "",
            ParserContentPolicy::DisallowScriptingAndPluginContent,
            true,
        )
        .map_err(|_| FragmentError::InvalidOffsets)?
        .ok_or(FragmentError::ParseFailed)
    }
    fn ContainsStyleElements(&self, fragment: &usize) -> bool {
        ContainsStyleElements(self.document.borrow().GetDocument(), *fragment)
    }
    fn StripSvgUseNonLocalHrefs(&mut self, fragment: &usize) -> bool {
        StripSvgUseNonLocalHrefs(self.document.borrow_mut().GetDocumentMut(), *fragment)
    }
    fn Serialize(
        &mut self,
        fragment: &usize,
        inline_styles: bool,
    ) -> Result<Vec<u16>, FragmentError> {
        if !inline_styles {
            return Ok(self.exporter.SerializeNode(&MarkupNodeContext {
                document: self.document.borrow().GetDocument(),
                node: *fragment,
                resolve_urls: ResolveUrls::None,
            }));
        }
        let body = self.document.borrow()
            .GetDocument()
            .BodyElement()
            .ok_or(FragmentError::ParseFailed)?;
        self.document.borrow_mut().GetDocumentMut().AppendChild(body, *fragment);
        let result = self.lifecycle.WithMarkupView(&|document, layout, styles| {
            self.exporter
                .SerializeRange(&MarkupRangeContext {
                    document,
                    layout,
                    styles,
                    source: MarkupRangeSource::StagingBody { body },
                    options: CreateMarkupOptions {
                        annotate_for_interchange: true,
                        for_markup_sanitization: true,
                        ..Default::default()
                    },
                })
                .map_err(|error| match error {
                    SerializationError::UnsupportedResource => {
                        FragmentError::UnsupportedResource
                    }
                    _ => FragmentError::RequiresStyleSanitization,
                })
        });
        // Source removes body children after each styled serialization, even
        // when this embedding cannot represent a required CSS resource value.
        let mut owner = self.document.borrow_mut();
        let document = owner.GetDocumentMut();
        while let Some(child) = document
            .Node(body)
            .Children()
            .first()
            .copied()
        {
            document.Remove(child);
        }
        result
    }
    fn ParseAndSerializeFinal(
        &mut self,
        markup: &[u16],
        base_url: &str,
        resolve: ResolveUrls,
    ) -> Result<Vec<u16>, FragmentError> {
        let fragment = markup_fragment::CreateFragmentFromMarkup(
            self.document.borrow_mut().GetDocumentMut(),
            markup,
            base_url,
            ParserContentPolicy::DisallowScriptingAndPluginContent,
            true,
        );
        Ok(self.exporter.SerializeNode(&MarkupNodeContext {
            document: self.document.borrow().GetDocument(),
            node: fragment,
            resolve_urls: resolve,
        }))
    }
}

/// serialization.cc:860-932 with kIncludeNode; `resolve` is its
/// should_resolve_urls (the header default is ResolveUrls::kNone; the
/// async Clipboard readers pass kAll).
pub fn CreateStrictlyProcessedMarkupWithContext(
    exporter: &dyn IMarkupExportEngine,
    host: &dyn MarkupSanitizationHost,
    markup: &[u16],
    start: usize,
    end: usize,
    base_url: &str,
    resolve: ResolveUrls,
) -> Result<Option<Vec<u16>>, FragmentError> {
    if markup.is_empty() {
        return Ok(None);
    }
    let document = Rc::new(RefCell::new(CreateStagingDocumentForMarkupSanitization()));
    let lifecycle = host.CreateLifecycle(Rc::downgrade(&document));
    let mut staging = StagingDocument {
        exporter,
        document,
        lifecycle,
    };
    // serialization.cc:854-937. Require a fixed point within 16 passes.
    // Only the first pass uses the supplied fragment offsets.
    let mut current = std::borrow::Cow::Borrowed(markup);
    let mut offsets = start..end;
    for _ in 0..16 {
        let fragment = staging.ParseWithContext(&current, offsets.start, offsets.end)?;
        let needs_style = staging.ContainsStyleElements(&fragment);
        let stripped_use = staging.StripSvgUseNonLocalHrefs(&fragment);
        let next = staging.Serialize(&fragment, needs_style || stripped_use)?;
        if next == current.as_ref() {
            return staging
                .ParseAndSerializeFinal(&next, base_url, resolve)
                .map(Some);
        }
        offsets = 0..next.len();
        current = std::borrow::Cow::Owned(next);
    }
    Ok(None)
}
/// Source creates the final native fragment in the live target Document only
/// after stabilization. The staging arena and every compiled style stay private.
pub(super) fn Import(
    exporter: &dyn IMarkupExportEngine,
    host: &dyn MarkupSanitizationHost,
    target: &InteractionDocument,
    identity: u128,
    markup: &[u16],
    start: usize,
    end: usize,
    base_url: &str,
) -> Result<Option<dom::Node>, FragmentError> {
    let Some(markup) = CreateStrictlyProcessedMarkupWithContext(
        exporter,
        host,
        markup,
        start,
        end,
        "",
        ResolveUrls::None,
    )?
    else {
        return Ok(None);
    };
    let mut owner = target.borrow_mut();
    let document = owner.GetDocumentMut();
    if !document.IsActive() || document.RootHandle().Identity() != identity {
        return Err(FragmentError::DocumentChanged);
    }
    let scripting_flag = document.ScriptingEnabled();
    let fragment = markup_fragment::CreateFragmentFromMarkup(
        document,
        &markup,
        base_url,
        ParserContentPolicy::DisallowScriptingAndPluginContent,
        scripting_flag,
    );
    Ok(Some(document.NodeHandle(fragment)))
}
