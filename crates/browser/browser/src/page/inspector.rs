//! Native document and CSS queries on the owning document sequence. Share the selector
//! collector, inline backing and used-value reads with CSSOM and editing.
use super::{frame_dom_host, Page};
pub use cssom::CSSDeclaration;
use javascript::javascript_runtime::HostValue;
pub use webapi::realm_global::PerformanceEntry;
use webapi_css::computed_style::{ComputedStylePseudo, GetPropertyValue};

use browser_inspection::dom::{Edit as Action, Kind};
use dom::{dom_mutation::{DOMMutation, DOMMutationType as Change}, DOMNodeType as Type};

/// The main frame client installs one observer for the Page. Frame attachment
/// and removal cover the whole tree. DOM and load probes follow the frame client.
pub trait DocumentObserver {
    fn frame_installed(
        &self, id: u64, parent: Option<u64>, url: &str, name: &[u16], mime: String,
        navigation: Option<std::time::Instant>,
    );
    fn frame_removed(&self, id: u64);
    fn within_document(&self, url: &str);
    fn dom_content_loaded(&self);
    fn load_finished(&self);
    fn mutation(&self, document: InspectorTree<'_>, change: &DOMMutation);
}

/// The inspector only borrows a document for the duration of a query or
/// notification. Only opaque node handles survive the borrow.
#[derive(Clone, Copy)]
pub struct InspectorTree<'a>(pub(super) &'a dom::Document);

pub struct InspectorNode<'a> {
    pub id: u64,
    pub kind: Kind,
    pub name: &'a str,
    pub value: &'a str,
    pub html: bool,
    pub children: &'a [usize],
    attributes: &'a [dom::persistent_document::DOMAttribute],
}
impl<'a> InspectorNode<'a> {
    pub fn attributes(&self) -> impl Iterator<Item = (&'a str, &'a str, &'a str)> + 'a {
        self.attributes.iter().map(|a| (a.prefix.as_str(), a.local_name.as_str(), a.value.as_str()))
    }
}

pub enum InspectorChange<'a> {
    Attribute(&'a str, Option<&'a str>),
    Inserted { child: usize, previous: Option<usize> },
    Removed(u64),
    Text(&'a str),
    Count(usize),
}

impl<'a> InspectorTree<'a> {
    pub fn root(self) -> usize { self.0.Root() }
    pub fn handle(self, index: usize) -> dom::Node { self.0.NodeHandle(index) }
    pub fn index(self, node: dom::Node) -> Option<usize> { node.Index(self.0) }
    pub fn parent(self, index: usize) -> Option<usize> { self.0.Node(index).Parent() }
    pub fn find(self, id: u64) -> Option<usize> { self.0.FindNodeById(id) }
    pub fn element_id(self, index: usize) -> Option<u64> {
        let n = self.0.Node(index);
        (n.Type() == Type::kElement).then(|| n.Id())
    }
    pub fn resolve(self, (arena, id): (u64, u64)) -> Result<usize, String> {
        self.find(id).filter(|_| self.0.ArenaId() == arena)
            .ok_or_else(|| "Stale node".into())
    }
    pub fn node(self, index: usize) -> InspectorNode<'a> {
        let n = self.0.Node(index);
        let kind = match n.Type() {
            Type::kElement => Kind::Element,
            Type::kText => Kind::Text,
            Type::kComment => Kind::Comment,
            Type::kDocument => Kind::Document,
            Type::kDocumentType => Kind::DocumentType,
            Type::kDocumentFragment => Kind::Fragment,
            Type::kProcessingInstruction => Kind::ProcessingInstruction,
        };
        InspectorNode {
            id: n.Id(),
            kind,
            name: n.Name(),
            value: n.Data(),
            children: n.Children(),
            attributes: if matches!(kind, Kind::Element) { n.Attributes() } else { &[] },
            html: matches!(kind, Kind::Element)
                && n.Namespace() == dom::DOMNamespace::kHTML
                && self.0.IsInHTMLDocument(index),
        }
    }

    pub fn change(self, m: &'a DOMMutation) -> Option<(usize, InspectorChange<'a>)> {
        use InspectorChange as Event;
        let index = self.find(m.target_node_id)?;
        let n = self.0.Node(index);
        let change = match m.mutation_type {
            Change::kSetAttribute | Change::kRemoveAttribute => Event::Attribute(
                &m.name, n.FindAttribute(&m.name).map(|a| a.value.as_str()),
            ),
            Change::kAppendChild | Change::kInsertBefore => {
                let child = self.find(m.child_node_id)?;
                let siblings = n.Children();
                let at = siblings.iter().position(|&s| s == child)?;
                Event::Inserted { child, previous: at.checked_sub(1).map(|i| siblings[i]) }
            }
            Change::kRemoveChild => Event::Removed(m.child_node_id),
            Change::kReplaceCharacterData | Change::kSetTextContent if n.Type() == Type::kText => {
                Event::Text(n.Data())
            }
            Change::kSetTextContent | Change::kSetInnerHTML | Change::kReplaceChild => {
                Event::Count(n.Children().len())
            }
            _ => return None,
        };
        Some((index, change))
    }

    pub(super) fn edit(self, node: dom::Node, edit: Action) -> Result<DOMMutation, String> {
        let mut m = DOMMutation {
            target_node_id: node.Id(),
            ..Default::default()
        };
        {
            let tree = self.0;
            let i = node.Index(tree).ok_or("Stale node")?;
            let element = || {
                node.IsElementNode(tree)
                    .then_some(())
                    .ok_or("Expected an element")
            };
            match edit {
                Action::Attribute(mut name, value) => {
                    element()?;
                    if tree.Node(i).Namespace() == dom::DOMNamespace::kHTML && tree.IsInHTMLDocument(i)
                    {
                        name.make_ascii_lowercase();
                    }
                    m.mutation_type = if value.is_some() {
                        Change::kSetAttribute
                    } else {
                        Change::kRemoveAttribute
                    };
                    m.name = name;
                    m.value = value.unwrap_or_default();
                }
                Action::Text(text) => {
                    if !matches!(tree.Node(i).Type(), Type::kText | Type::kComment) {
                        return Err("Expected character data".into());
                    }
                    m.mutation_type = Change::kSetTextContent;
                    m.value = text;
                }
                Action::OuterHtml(html) => {
                    element()?;
                    let parent = tree.Node(i).Parent().ok_or("Detached node")?;
                    if tree.Node(parent).Type() == Type::kDocument {
                        return Err("Cannot replace document element".into());
                    }
                    m.mutation_type = Change::kSetOuterHTML;
                    m.value = html;
                }
                Action::Remove => {
                    let parent = tree.Node(i).Parent().ok_or("Detached node")?;
                    m.mutation_type = Change::kRemoveChild;
                    m.target_node_id = tree.Node(parent).Id();
                    m.child_node_id = node.Id();
                }
            }
        }
        Ok(m)
    }
}

impl Page {
    pub fn InspectTree<R>(&self, read: impl FnOnce(InspectorTree<'_>) -> R) -> R {
        let owner = self.Document();
        read(InspectorTree(owner.GetDocument()))
    }
}

pub struct MatchedStyles {
    pub inline: Vec<CSSDeclaration>,
    pub rules: Vec<(String, Vec<CSSDeclaration>, Option<(u64, [u32; 4], String)>)>,
}

impl Page {
    pub fn InspectorMetrics(&self) -> (f64, f64, usize, usize) {
        let clock = self.state.MainWindowPerformanceTiming();
        (
            clock.TimeOrigin() / 1000.,
            clock.MonotonicElapsed().as_secs_f64(),
            self.Document().GetDocument().NodeCount(),
            self.state.FrameTree().FramesInTreeOrder().len(),
        )
    }

    pub fn ObserveMetrics(&self, observer: Option<webapi::realm_global::MetricObserver>) -> bool {
        let Some(window) = self.MainWindow() else {
            return false;
        };
        let bindings = window.web_api.DOMBindings();
        let attached = bindings.borrow().ObserveMetrics(observer);
        attached
    }

    pub fn TraceFrameTree(&self) {
        use browser_tracing::timeline as tl;
        let tree = self.state.FrameTree();
        tl::instant(
            "__metadata",
            "thread_name",
            &|| tl::json!({"name":"CrRendererMain"}),
        );
        tl::instant(tl::DETAIL, "TracingStartedInBrowser", &|| {
            let frames: Vec<_> = tree
                .FramesInTreeOrder()
                .iter()
                .map(|frame| frame.TraceFrameData(frame.Loader().Query().CurrentURL()))
                .collect();
            tl::json!({"data":{"persistentIds":true, "frameTreeNodeId":tree.root, "frames":frames}})
        });
    }

    fn InspectorElement(&self, node: dom::Node) -> Result<usize, String> {
        let doc = self.MainDocument();
        let index = {
            let owner = doc.engines.document.borrow();
            let tree = owner.GetDocument();
            node.Index(tree).filter(|_| node.IsElementNode(tree))
        };
        index
            .filter(|_| frame_dom_host::UpdateStyleAndLayoutForNode(&doc, node.Id()))
            .ok_or_else(|| "No element with this nodeId in the current document".into())
    }

    pub fn InspectorPromise(
        &self,
        value: &javascript::javascript_runtime::JavaScriptValue,
    ) -> Result<javascript::javascript_runtime::InspectorPromise, String> {
        let window = self.MainWindow().ok_or("Detached window")?;
        let mut state = None;
        window
            .WithHostRuntime(&mut |host| state = Some(host.InspectorPromise(value)))
            .map_err(|e| e.to_string())?;
        state.ok_or_else(|| "Detached window".into())
    }
    pub fn InspectorJSON(
        &self,
        value: &javascript::javascript_runtime::JavaScriptValue,
    ) -> Result<String, String> {
        let window = self.MainWindow().ok_or("Detached window")?;
        let mut json = None;
        window
            .WithHostRuntime(&mut |host| json = host.InspectorJSON(value))
            .map_err(|e| e.to_string())?;
        json.ok_or_else(|| "Object could not be returned by value".into())
    }
    pub fn InspectorProperties(
        &self,
        value: &javascript::javascript_runtime::JavaScriptValue,
        limit: usize,
    ) -> Result<javascript::javascript_runtime::InspectorProperties, String> {
        let window = self.MainWindow().ok_or("Detached window")?;
        let mut properties = None;
        window
            .WithHostRuntime(&mut |host| properties = host.InspectorOwnProperties(value, limit))
            .map_err(|e| e.to_string())?;
        properties.ok_or_else(|| "Cannot inspect this object".into())
    }
    pub fn InspectorHitTest(&self, x: f64, y: f64) -> Option<u64> {
        frame_dom_host::HitTestPoint(&self.MainDocument(), x, y, false)?
            .into_iter()
            .next()
    }
    pub fn InspectorQuads(&self, node: dom::Node) -> Result<[Vec<[f32; 8]>; 4], String> {
        self.InspectorElement(node)?;
        let doc = self.MainDocument();
        let zoom = doc.engines
            .document
            .borrow()
            .GetDocument()
            .StandardizedBrowserZoomEnabled();
        let _lease = super::LeaseLayoutDocument(&doc.engines.document);
        let layout = doc.engines.layout.as_ref().ok_or("No layout")?.layout().borrow();
        let output = layout.Query().Output().ok_or("No layout")?;
        let item = output.Node(node.Id()).ok_or("No layout box for node")?;
        Ok(item.BoxModelQuads(zoom).map(|quads| {
            quads
                .into_iter()
                .map(|q| {
                    [
                        q.p1().x(),
                        q.p1().y(),
                        q.p2().x(),
                        q.p2().y(),
                        q.p3().x(),
                        q.p3().y(),
                        q.p4().x(),
                        q.p4().y(),
                    ]
                })
                .collect()
        }))
    }
    pub fn InspectorQuery(
        &self,
        node: dom::Node,
        selector: &str,
    ) -> Result<Vec<dom::Node>, String> {
        let window = self.MainWindow().ok_or("Detached window")?;
        let service = window.web_api.DOMBindings().borrow().SelectorQueryOwner();
        let doc = self.MainDocument();
        let owner = doc.engines.document.borrow();
        let tree = owner.GetDocument();
        let index = node.Index(tree).ok_or("Stale node")?;
        let matches = service
            .borrow_mut()
            .QueryAll(tree, index, selector)
            .map_err(|_| "Invalid selector")?;
        Ok(matches.into_iter().map(|i| tree.NodeHandle(i)).collect())
    }
    pub fn InspectorOuterHTML(&self, node: dom::Node) -> Result<String, String> {
        let doc = self.MainDocument();
        let owner = doc.engines.document.borrow();
        let tree = owner.GetDocument();
        Ok(webapi::dom_bindings::OuterHTML(
            tree,
            node.Index(tree).ok_or("Stale node")?,
        ))
    }
    pub fn InspectorComputedStyle(
        &self,
        node: dom::Node,
    ) -> Result<Vec<(&'static str, String)>, String> {
        self.RequireStyle().map_err(|e| e.to_string())?;
        let index = self.InspectorElement(node)?;
        let doc = self.MainDocument();
        let owner = doc.engines.document.Handle();
        // DevTools can query a style-only document outside a rendering turn.
        // Serializing grid defaults can allocate managed track lists even then.
        let mut heap = foundation::LayoutHeapScope::new();
        heap.DeferCollection();
        let mut tracks = frame_dom_host::ReadGridTracks(doc.clone());
        let mut metric = frame_dom_host::ReadMetric(doc);
        // Use the active CSS registry and the same used-value path as
        // getComputedStyle. Reduced builds omit unregistered longhands.
        Ok(style::queries::InspectorLonghands()
            .filter_map(|name| {
                let result = GetPropertyValue(
                    &owner,
                    index,
                    ComputedStylePseudo::None,
                    name,
                    None,
                    Some(&mut metric),
                    Some(&mut tracks),
                    None,
                )?;
                match result.value {
                    HostValue::String(value) if !value.is_empty() => Some((name, value)),
                    _ => None,
                }
            })
            .collect())
    }

    pub fn InspectorSheetText(&self, id: u64) -> Result<String, String> {
        let doc = self.MainDocument();
        let owner = doc.engines.document.borrow();
        let sheet = owner
            .GetDocument()
            .StyleSheets(None)
            .iter()
            .find(|s| s.Identity() == id)
            .ok_or("Unknown style sheet")?;
        Ok(sheet.SourceText().to_owned())
    }
    pub fn InspectorSetStyle(
        &mut self,
        id: u64,
        range: [u32; 4],
        text: &str,
    ) -> Result<(Vec<CSSDeclaration>, Option<(u64, [u32; 4], String)>), String> {
        self.RequireStyle().map_err(|e| e.to_string())?;
        let doc = self.MainDocument();
        let frame = doc.Frame().ok_or("Detached frame")?;
        let mut result = Err("Style engine does not support declaration edits");
        let invalidation = doc.Style().borrow_mut().Apply(
            &mut doc.engines.document.borrow_mut(),
            style::mutation::StyleMutation::InspectorDeclarations {
                sheet_id: id,
                range,
                text,
                result: &mut result,
            },
        );
        let (position, index) = result?;
        let lifecycle = doc.engines.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.ScheduleVisualUpdate();
        frame.ApplyInvalidation(invalidation);
        lifecycle.UpdateStyleAndLayout();
        self.Lifecycle()
            .UpdateFrameAndStartVisibleDeferredImages()
            .map_err(|e| e.to_string())?;
        let owner = doc.engines.document.borrow();
        let sheet = owner
            .GetDocument()
            .StyleSheets(None)
            .get(position)
            .ok_or("Sheet removed")?;
        Ok((
            style::queries::InspectorDeclarations(sheet, index)?,
            style::queries::InspectorRuleSource(sheet, index),
        ))
    }
    pub fn InspectorMatchedStyles(&self, node: dom::Node) -> Result<MatchedStyles, String> {
        let index = self.InspectorElement(node)?;
        let doc = self.MainDocument();
        let owner = doc.engines.document.borrow();
        let tree = owner.GetDocument();
        let inline = style::queries::InspectorInlineDeclarations(tree, index);
        let rules = doc.engines
            .style
            .as_ref()
            .ok_or("Page has no style engine")?
            .style()
            .borrow_mut()
            .InspectorRulesForElement(tree, index)
            .map_err(|e| format!("Matching author styles failed: {e:?}"))?;
        Ok(MatchedStyles {
            inline,
            rules,
        })
    }
}
