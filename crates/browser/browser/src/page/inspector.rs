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
        window
            .web_api
            .DOMBindings()
            .borrow()
            .ObserveMetrics(observer);
        true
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
            let owner = doc.document.borrow();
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
    ) -> Result<Vec<javascript::javascript_runtime::InspectorProperty>, String> {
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
        let zoom = doc
            .document
            .borrow()
            .GetDocument()
            .StandardizedBrowserZoomEnabled();
        let _lease = super::LeaseLayoutDocument(&doc.document);
        let layout = doc.layout.borrow();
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
        let owner = doc.document.borrow();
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
        let owner = doc.document.borrow();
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
        let index = self.InspectorElement(node)?;
        let doc = self.MainDocument();
        let owner = doc.document.Handle();
        let mut metric = frame_dom_host::ReadMetric(doc);
        // Use the active CSS registry and the same used-value path as
        // getComputedStyle. Reduced builds omit unregistered longhands.
        use style::css_property_names::{CSSPropertyIDList, RegisteredPropertyName};
        use style::properties::css_property::CSSProperty;
        Ok(CSSPropertyIDList
            .into_iter()
            .filter_map(|id| {
                let name = RegisteredPropertyName(id)?;
                let property = CSSProperty::Get(id);
                if !property.IsLonghand() || property.IsInternal() || property.IsVisited() {
                    return None;
                }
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
        let owner = doc.document.borrow();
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
        use style::document_style_engine::DocumentStyleEngine as Style;
        let doc = self.MainDocument();
        let frame = doc.Frame().ok_or("Detached frame")?;
        let (position, index) = {
            let mut owner = doc.document.borrow_mut();
            let tree = owner.GetDocumentMut();
            let root = tree.Root();
            let (pos, sheet) = tree
                .StyleSheetsForNodeMut(root)
                .iter_mut()
                .enumerate()
                .find(|(_, s)| s.Identity() == id)
                .ok_or("Unknown style sheet")?;
            let contents =
                style::cssom_rules::SheetContents(sheet, &[]).ok_or("Sheet not loaded")?;
            let i = (0..contents.RuleCount())
                .find(|&i| {
                    matches!(
                        contents.RuleAt(i).as_ref(),
                        style::style_rule::StyleRuleBase::Style(_)
                    ) && Style::InspectorRuleSource(sheet, i).is_some_and(|(_, r, _)| r == range)
                })
                .ok_or("Stale or unsupported declaration range")?;
            let edit = style::cssom_rules::SetDeclarations(sheet, &[i as u32], text)
                .map_err(|_| "Could not edit declarations")?;
            if edit.changed {
                tree.MarkCSSOMEditsPending();
            }
            (pos, i)
        };
        let lifecycle = doc.document.borrow().GetDocument().Lifecycle().clone();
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
        let owner = doc.document.borrow();
        let sheet = owner
            .GetDocument()
            .StyleSheets(None)
            .get(position)
            .ok_or("Sheet removed")?;
        let contents = style::cssom_rules::SheetContents(sheet, &[]).ok_or("Sheet not loaded")?;
        if index >= contents.RuleCount() {
            return Err("Rule removed".into());
        }
        let rule = contents.RuleAt(index);
        let style::style_rule::StyleRuleBase::Style(rule) = rule.as_ref() else {
            return Err("Missing style rule".into());
        };
        Ok((
            style::style_sheet_projection::ProjectDeclarations(&rule.Properties()),
            Style::InspectorRuleSource(sheet, index),
        ))
    }
    pub fn InspectorMatchedStyles(&self, node: dom::Node) -> Result<MatchedStyles, String> {
        use style::parser::css_parser_mode::CSSParserMode;
        use style::style_sheet_projection::{ProjectDeclarations, ResolveInlineStyle};
        let index = self.InspectorElement(node)?;
        let doc = self.MainDocument();
        let owner = doc.document.borrow();
        let tree = owner.GetDocument();
        let element = tree.Node(index);
        let mode = if element.Namespace() == dom::DOMNamespace::kHTML
            && tree.GetCompatibilityMode() != dom::persistent_document::CompatibilityMode::kQuirks
        {
            CSSParserMode::kHTMLStandardMode
        } else {
            CSSParserMode::kHTMLQuirksMode
        };
        let inline = ResolveInlineStyle(&element.InlineStyle(), mode);
        let rules = doc
            .style
            .borrow_mut()
            .InspectorRulesForElement(tree, index)
            .map_err(|e| format!("Matching author styles failed: {e:?}"))?;
        Ok(MatchedStyles {
            inline: ProjectDeclarations(&inline.Declarations()),
            rules,
        })
    }
}
