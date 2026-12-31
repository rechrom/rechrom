//! Native CSS queries on the owning document sequence. Share the selector
//! collector, inline backing and used-value reads with CSSOM and editing.
use super::{frame_dom_host, Page};
pub use cssom::CSSDeclaration;
use javascript::javascript_runtime::HostValue;
pub use webapi::realm_global::PerformanceEntry;
use webapi_css::computed_style::{ComputedStylePseudo, GetPropertyValue};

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
        let (position, index) = {
            let mut owner = doc.engines.document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let root = tree.Root();
            let (pos, sheet) = tree
                .StyleSheetsForNodeMut(root)
                .iter_mut()
                .enumerate()
                .find(|(_, s)| s.Identity() == id)
                .ok_or("Unknown style sheet")?;
            let i = style::queries::InspectorDeclarationIndex(sheet, range)?;
            let edit = style::cssom_rules::SetDeclarations(sheet, &[i as u32], text)
                .map_err(|_| "Could not edit declarations")?;
            if edit.changed {
                tree.MarkCSSOMEditsPending();
            }
            (pos, i)
        };
        let lifecycle = doc.engines.document.borrow().GetDocument().Lifecycle().clone();
        lifecycle.ScheduleVisualUpdate();
        frame.ApplyInvalidation(foundation::LifecycleInvalidation {
            style: true,
            active_style_sheets: true,
            ..foundation::LifecycleInvalidation::NONE
        });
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
