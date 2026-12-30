//! SVGUseElement's retained, document-owned instance lifecycle.
//! Pinned Blink: svg_use_element.cc BuildPendingResource/CreateInstanceTree,
//! PostProcessInstanceTree, AttachShadowTree and HasCycleUseReferencing.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SVGUseInstanceStatus {
    Ready,
    MissingTarget,
    DisallowedTarget,
    CyclicReference,
    UnsupportedReference,
    /// A structurally external href (svg_use_element.cc
    /// IsStructurallyExternal): the target lives in an
    /// SVGResourceDocumentContent. Rechrom does not fetch resource documents
    /// yet, so the document stays unloaded and ResolveTargetElement returns
    /// null: an empty instance, as Blink has before the load completes.
    ExternalDocumentNotLoaded,
    UnsupportedViewport,
    UnsupportedSwitch,
}

/// A use element's href (SVGUseElement::element_url_ after
/// UpdateTargetReference).
enum SVGUseReference {
    None,
    Local(String),
    External { url: String, id: String },
    /// Structurally external, but UpdateTargetReference fetches nothing: an
    /// invalid URL, or one without a fragment.
    ExternalWithoutDocument,
}

/// The Document's SVGResourceDocumentContent for one URL (the Page's
/// SVGDocumentResourceTracker entry). The loaded resource Document is a
/// Document node of this arena with no browsing context, as DOMParser's
/// Documents are; Blink hosts it in an IsolatedSVGDocumentHost
/// (svg_resource_document_content.cc:123-146, ProcessingMode::kStatic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SVGResourceDocumentState {
    Loading,
    Loaded(usize),
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SVGUseInstancePlan {
    status: SVGUseInstanceStatus,
    root: Option<Box<InstanceNode>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InstanceNode {
    source: usize,
    kind: DOMNodeType,
    namespace: DOMNamespace,
    name: String,
    data: String,
    attributes: Vec<DOMAttribute>,
    children: Vec<InstanceNode>,
    instance: Option<SVGUseInstancePlan>,
}

// SVGUseElement::IsDisallowedElement. Disallowed subtrees are removed before
// connecting clones; this is distinct from supported SVG features not yet
// implemented in our layout/resource owners.
fn allowed(node: &DOMNode) -> bool {
    node.Type() != DOMNodeType::kElement
        || (node.Namespace() == DOMNamespace::kSVG
            && matches!(
                node.Name(),
                "a" | "circle"
                    | "desc"
                    | "ellipse"
                    | "g"
                    | "image"
                    | "line"
                    | "metadata"
                    | "path"
                    | "polygon"
                    | "polyline"
                    | "rect"
                    | "svg"
                    | "switch"
                    | "symbol"
                    | "text"
                    | "textPath"
                    | "title"
                    | "tspan"
                    | "use"
            ))
}

/// DecodeURLEscapeSequences(fragment, DecodeURLMode::kUTF8OrIsomorphic)
/// (platform/weborigin/kurl.cc): %XX escapes decoded; bytes that are not
/// UTF-8 map isomorphically to code points.
fn DecodeFragmentIdentifier(fragment: &str) -> String {
    if !fragment.contains('%') {
        return fragment.to_owned();
    }
    let bytes = fragment.as_bytes();
    let hex = |b: u8| (b as char).to_digit(16).map(|n| n as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(a), Some(b)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(a * 16 + b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    match String::from_utf8(out) {
        Ok(text) => text,
        Err(error) => error.into_bytes().into_iter().map(char::from).collect(),
    }
}

impl PersistentDocument {
    pub fn SVGUseInstanceStatus(&self, host: usize) -> Option<SVGUseInstanceStatus> {
        (self.svg_use_inputs_revision == Some(self.svg_use_input_revision))
            .then(|| self.svg_use_instance_status.get(&host).copied())
            .flatten()
    }

    /// The status of the instance tree currently attached to `host`
    /// (SVGUseElement's UA shadow tree as last built). Layout reads the
    /// attached tree as Blink's LayoutSVGTransformableContainer reads the
    /// use element's current shadow tree: a later DOM change only schedules
    /// a rebuild (SVGUseElement::InvalidateShadowTree ->
    /// Document::ScheduleUseShadowTreeUpdate, svg_use_element.cc:480-500),
    /// which the next Document::UpdateStyleAndLayoutTree performs. None only
    /// for an element whose instance tree was never built.
    pub fn AttachedSVGUseInstanceStatus(&self, host: usize) -> Option<SVGUseInstanceStatus> {
        self.svg_use_instance_status.get(&host).copied()
    }

    /// Document::NeedsFullLayoutTreeUpdate's `use_elements_needing_update_`
    /// term (document.cc NeedsFullLayoutTreeUpdate): a connected use
    /// element's instance inputs may have changed since the last
    /// UpdateUseShadowTreesIfNeeded. The SVG use input revision (structure,
    /// character data, ids, the base URL and SVG attributes) is the
    /// conservative stand-in for Blink's per-use IdTargetObserver and
    /// target-mutation scheduling.
    pub fn NeedsSVGUseInstanceUpdate(&self) -> bool {
        if foundation::WEB_MODULES.svg.is_none() {
            return false;
        }
        !self.svg_use_instances.is_empty()
            && self.svg_use_inputs_revision != Some(self.svg_use_input_revision)
    }

    pub fn SVGUseInstanceRoot(&self, host: usize) -> Option<usize> {
        (self.AttachedSVGUseInstanceStatus(host) == Some(SVGUseInstanceStatus::Ready))
            .then(|| self.ShadowRoot(host))
            .flatten()
            .and_then(|root| self.arena[root].children.first().copied())
    }

    /// Shared tree-scoped local lookup for SVG resource owners. Corresponding
    /// elements retain the originating source scope, not the clone's ID table.
    pub fn FindSVGResourceById(&self, element: usize, id: &str) -> Option<usize> {
        let origin = self.CorrespondingSVGElement(element).unwrap_or(element);
        self.FindElementByIdInTreeScope(origin, id)
            .filter(|&target| self.IsConnectedToDocument(target))
    }

    /// Called by document lifecycle assembly before style resolution. Source
    /// plans carry tree-scoped first-ID identity and attributes, never computed
    /// style. Unchanged plans preserve node identity. Changed plans detach the
    /// old tree before connecting the replacement, including nested use roots.
    /// The revision gate is conservative; selective ID observers are a future
    /// optimization, not a second resource or style owner.
    pub fn UpdateSVGUseInstances(&mut self) -> bool {
        if foundation::WEB_MODULES.svg.is_none() {
            return false;
        }
        if self.svg_use_inputs_revision == Some(self.svg_use_input_revision) {
            return false;
        }
        // Document::UpdateUseShadowTreesIfNeeded (document.cc) walks only
        // `use_elements_needing_update_`: a document that never created an SVG
        // <use> element has none, and no instance tree to drop.
        if !self.has_svg_use_elements && self.svg_use_instances.is_empty() {
            self.svg_use_inputs_revision = Some(self.svg_use_input_revision);
            return false;
        }
        // SVGUseElement's document lifecycle visits connected source hosts.
        // Allocation history and generated instance trees cannot add pending
        // source elements. Traverse the active DOM/shadow ownership edges.
        let mut hosts = Vec::new();
        let mut pending = vec![self.root];
        while let Some(node) = pending.pop() {
            if self.CorrespondingSVGElement(node).is_some() {
                continue;
            }
            if self.arena[node].IsElement("use", DOMNamespace::kSVG) {
                hosts.push(node);
            }
            pending.extend_from_slice(self.arena[node].Children());
            if let Some(root) = self.ShadowRoot(node) {
                pending.push(root);
            }
        }
        let active = hosts.iter().copied().collect::<HashSet<_>>();
        let obsolete = self
            .svg_use_instances
            .keys()
            .copied()
            .filter(|host| !active.contains(host))
            .collect::<Vec<_>>();
        let mut changed = false;
        for host in obsolete {
            self.DetachSVGUseInstance(host);
            self.svg_use_instances.remove(&host);
            self.svg_use_instance_status.remove(&host);
            changed = true;
        }
        // Compute all source plans before mutating any shadow tree. ID lookup
        // is in the source TreeScope, never an arena scan or a clone's scope.
        let plans = hosts
            .into_iter()
            .map(|host| {
                let mut ancestors = Vec::new();
                let mut parent = self.ParentOrShadowHostElement(host);
                while let Some(node) = parent {
                    ancestors.push(self.CorrespondingSVGElement(node).unwrap_or(node));
                    parent = self.ParentOrShadowHostElement(node);
                }
                (host, self.SVGUsePlan(host, &ancestors))
            })
            .collect::<Vec<_>>();
        // SVGUseElement::UpdateTargetReference -> SVGResourceDocumentContent::
        // Fetch (svg_use_element.cc:241-259) for each structurally external
        // reference whose document is not yet requested.
        for (host, plan) in &plans {
            if plan.status != SVGUseInstanceStatus::ExternalDocumentNotLoaded {
                continue;
            }
            if let SVGUseReference::External { url, .. } = self.SVGUseReference(*host) {
                if !self.svg_resource_documents.contains_key(&url) {
                    self.svg_resource_documents
                        .insert(url.clone(), SVGResourceDocumentState::Loading);
                    self.pending_svg_resource_document_fetches.push(url);
                }
            }
        }
        for (host, plan) in plans {
            if self.svg_use_instances.get(&host) == Some(&plan) {
                continue;
            }
            self.DetachSVGUseInstance(host);
            let root = self
                .ShadowRoot(host)
                .unwrap_or_else(|| self.AttachShadowRoot(host, DOMShadowRootMode::kUserAgent));
            self.svg_use_instance_status.insert(host, plan.status);
            if let Some(target) = &plan.root {
                let instance = self.CloneSVGUseInstance(target);
                self.AppendChild(root, instance);
            }
            self.svg_use_instances.insert(host, plan);
            self.RecordFlatTreeChange(host);
            self.InvalidateNodeStyle(host);
            changed = true;
        }
        self.svg_use_inputs_revision = Some(self.svg_use_input_revision);
        changed
    }

    /// SVGUseElement::UpdateTargetReference (svg_use_element.cc:215-260):
    /// element_url_ = CompleteURL(href); the reference is local when the
    /// href starts with '#' or the completed URL equals the Document URL
    /// ignoring the fragment (IsStructurallyExternal, :187-190). An external
    /// reference names its SVGResourceDocumentContent by the URL without the
    /// fragment; one with no fragment fetches nothing
    /// (AllowSvgUseToReferenceExternalDocumentRoot is not enabled). The
    /// element id is the fragment, DecodeURLEscapeSequences(kUTF8OrIsomorphic)
    /// (ResolveTargetElement, :337-365).
    fn SVGUseReference(&self, host: usize) -> SVGUseReference {
        let node = &self.arena[host];
        // SVGURIReference prefers the unnamespaced SVG2 href, including an
        // explicitly empty value, over xlink:href.
        let href = node
            .attributes
            .iter()
            .find(|a| a.local_name == "href" && a.namespace_uri.is_empty() && a.prefix.is_empty())
            .or_else(|| {
                node.attributes.iter().find(|a| {
                    a.local_name == "href"
                        && (a.namespace_uri == "http://www.w3.org/1999/xlink"
                            || a.prefix == "xlink")
                })
            })
            .map(|a| a.value.as_str())
            .unwrap_or("");
        if href.is_empty() || href == "#" {
            return SVGUseReference::None;
        }
        if let Some(fragment) = href.strip_prefix('#') {
            return SVGUseReference::Local(DecodeFragmentIdentifier(fragment));
        }
        let complete = self.BaseURL().CompleteURL(href);
        let document = url::Url::parse(self.DocumentURL()).ok();
        // An invalid URL is structurally external with no document content.
        let Some(mut element_url) = complete else {
            return SVGUseReference::ExternalWithoutDocument;
        };
        let fragment = element_url.fragment().map(DecodeFragmentIdentifier);
        element_url.set_fragment(None);
        if let Some(mut document_url) = document {
            document_url.set_fragment(None);
            if element_url == document_url {
                return match fragment {
                    Some(id) => SVGUseReference::Local(id),
                    None => SVGUseReference::None,
                };
            }
        }
        match fragment {
            Some(id) if foundation::SVG_DOCUMENTS.is_some() => SVGUseReference::External {
                url: element_url.to_string(),
                id,
            },
            _ => SVGUseReference::ExternalWithoutDocument,
        }
    }

    /// SVGResourceDocumentContent::Fetch requests made by UpdateTargetReference
    /// since the last call, each document URL once (SVGDocumentResource
    /// coalescing in the Document's ResourceFetcher). The Document's resource
    /// fetcher starts them and reports each result through
    /// `DidLoadSVGResourceDocument`.
    pub fn TakePendingSVGResourceDocumentFetches(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending_svg_resource_document_fetches)
    }

    /// SVGResourceDocumentContent::LoadingFinished / UpdateStatus(kLoadError)
    /// followed by SVGUseElement::ResourceNotifyFinished
    /// (svg_use_element.cc:636-660): `document` is the loaded resource
    /// Document node, None for a load or decode error. Every use element
    /// observing the URL invalidates its shadow tree (InvalidateShadowTree).
    pub fn DidLoadSVGResourceDocument(&mut self, url: &str, document: Option<usize>) {
        let state = match document {
            Some(document) => SVGResourceDocumentState::Loaded(document),
            None => SVGResourceDocumentState::Failed,
        };
        self.svg_resource_documents.insert(url.to_owned(), state);
        self.svg_use_input_revision = self.svg_use_input_revision.wrapping_add(1);
    }

    fn SVGUsePlan(&self, host: usize, ancestors: &[usize]) -> SVGUseInstancePlan {
        use SVGUseInstanceStatus::*;
        let empty = |status| SVGUseInstancePlan { status, root: None };
        let node = &self.arena[host];
        let (id, target) = match self.SVGUseReference(host) {
            SVGUseReference::None => return empty(MissingTarget),
            SVGUseReference::ExternalWithoutDocument => return empty(ExternalDocumentNotLoaded),
            SVGUseReference::Local(id) => {
                // A use element inside a resource document resolves its local
                // references in that Document (OriginatingTreeScope), which is
                // not connected to this frame's Document.
                let host_connected = self.IsConnectedToDocument(host);
                let target = self
                    .FindElementByIdInTreeScope(host, &id)
                    .filter(|&target| !host_connected || self.IsConnectedToDocument(target));
                (id, target)
            }
            // SVGResourceDocumentContent::GetResourceTarget
            // (svg_resource_document_content.cc:219-233): getElementById in
            // the loaded resource Document; null while it loads or after an
            // error.
            SVGUseReference::External { url, id } => match self.svg_resource_documents.get(&url) {
                Some(SVGResourceDocumentState::Loaded(document)) => {
                    let target = self.FindElementByIdInTreeScope(*document, &id);
                    (id, target)
                }
                Some(SVGResourceDocumentState::Failed) => return empty(MissingTarget),
                Some(SVGResourceDocumentState::Loading) | None => {
                    return empty(ExternalDocumentNotLoaded);
                }
            },
        };
        if id.is_empty() {
            return empty(MissingTarget);
        }
        let id = id.as_str();
        let Some(target) = target else {
            return empty(MissingTarget);
        };
        if self.arena[target].Namespace() != DOMNamespace::kSVG || !allowed(&self.arena[target]) {
            return empty(DisallowedTarget);
        }
        if target == host
            || ancestors.iter().any(|&ancestor| {
                self.arena[ancestor].Namespace() == DOMNamespace::kSVG
                    && self.arena[ancestor]
                        .FindAttribute("id")
                        .is_some_and(|a| a.value == id)
            })
        {
            return empty(CyclicReference);
        }
        let mut branch = ancestors.to_vec();
        branch.push(host);
        match self.SVGInstanceNode(target, &mut branch) {
            Ok(mut root) => {
                // SVGUseElement::CreateInstanceTree creates an SVGSVGElement
                // viewport for a referenced <symbol>. A referenced <svg>
                // remains an SVGSVGElement. In both cases width/height on the
                // <use> override the referenced viewport dimensions; absent
                // dimensions retain the nested SVG 100% defaults.
                if matches!(self.arena[target].Name(), "svg" | "symbol") {
                    root.name = "svg".into();
                    for name in ["width", "height"] {
                        root.attributes.retain(|attribute| {
                            !(attribute.local_name == name && attribute.namespace_uri.is_empty())
                        });
                        if let Some(attribute) = node.attributes.iter().find(|attribute| {
                            attribute.local_name == name
                                && attribute.namespace_uri.is_empty()
                                && attribute.prefix.is_empty()
                        }) {
                            root.attributes.push(attribute.clone());
                        }
                    }
                }
                SVGUseInstancePlan {
                    status: Ready,
                    root: Some(Box::new(root)),
                }
            }
            Err(status) => empty(status),
        }
    }

    fn SVGInstanceNode(
        &self,
        source: usize,
        ancestors: &mut Vec<usize>,
    ) -> Result<InstanceNode, SVGUseInstanceStatus> {
        let node = &self.arena[source];
        if node.Name() == "switch" {
            return Err(SVGUseInstanceStatus::UnsupportedSwitch);
        }
        let instance = node
            .IsElement("use", DOMNamespace::kSVG)
            .then(|| self.SVGUsePlan(source, ancestors));
        ancestors.push(source);
        let children = node
            .children
            .iter()
            .copied()
            .filter(|&child| allowed(&self.arena[child]))
            .map(|child| self.SVGInstanceNode(child, ancestors))
            .collect::<Result<Vec<_>, _>>()?;
        ancestors.pop();
        Ok(InstanceNode {
            source,
            kind: node.node_type,
            namespace: node.namespace,
            name: node.name.clone(),
            data: node.data.to_string(),
            // SVGElement::CloneAttributesFrom reads synchronized attributes.
            attributes: node.Attributes().to_vec(),
            children,
            instance,
        })
    }

    fn CloneSVGUseInstance(&mut self, plan: &InstanceNode) -> usize {
        let clone = self.Allocate(
            plan.kind,
            plan.namespace,
            plan.name.clone(),
            plan.data.clone(),
            plan.attributes.clone(),
        );
        if plan.kind == DOMNodeType::kElement {
            self.SetCorrespondingSVGElement(clone, Some(plan.source));
        }
        for child in &plan.children {
            let child = self.CloneSVGUseInstance(child);
            self.AppendChild(clone, child);
        }
        if let Some(instance) = &plan.instance {
            let root = self.AttachShadowRoot(clone, DOMShadowRootMode::kUserAgent);
            self.svg_use_instance_status.insert(clone, instance.status);
            if let Some(target) = &instance.root {
                let child = self.CloneSVGUseInstance(target);
                self.AppendChild(root, child);
            }
        }
        clone
    }

    fn DetachSVGUseInstance(&mut self, host: usize) {
        let Some(root) = self.ShadowRoot(host) else {
            return;
        };
        let children = self.arena[root].children.clone();
        let mut pending = children.clone();
        while let Some(node) = pending.pop() {
            pending.extend_from_slice(&self.arena[node].children);
            if let Some(shadow) = self.ShadowRoot(node) {
                pending.extend_from_slice(&self.arena[shadow].children);
                self.shadow_roots.remove(&node);
                self.shadow_hosts.remove(&shadow);
            }
            self.corresponding_svg_elements.remove(&self.arena[node].id);
            self.svg_use_instance_status.remove(&node);
            self.RemoveResolvedStyle(node);
        }
        for child in children {
            self.Remove(child);
        }
    }
}
