//! Handoffs of the layout-backed Element and DocumentOrShadowRoot queries
//! to the DOM area over the `DOMBindingsHost` doors: Element.scrollIntoView
//! / scrollIntoViewIfNeeded (`webapi_dom::geometry_wrappers`),
//! Element.checkVisibility (Element::checkVisibility on the DOM owner after
//! the style door) and DocumentOrShadowRoot.elementFromPoint /
//! elementsFromPoint (the Page's hit test, retargeted by the DOM owner's
//! TreeScope). Page owns layout and the hit test.
use super::*;

impl DOMJavaScriptBindings {
    /// Element.scrollIntoView / scrollIntoViewIfNeeded (generated host
    /// members of Element; element.cc:2263-2385).
    pub(super) fn PrepareScrollIntoView(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        if !matches!(member, "scrollIntoView" | "scrollIntoViewIfNeeded") {
            return None;
        }
        let store = self.window_store.clone();
        webapi_dom::geometry_wrappers::PrepareScrollIntoView(
            &self.document,
            self.services.host.scroll_into_view.as_mut(),
            Rc::new(move |task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>| store.PostWindowTask(task)),
            receiver,
            member,
            arguments,
        )
    }

    /// Element.checkVisibility (generated host member of Element; element.cc:
    /// 13411-13498). The CheckVisibilityOptions dictionary crosses as its
    /// members in order (checkOpacity, checkVisibilityCSS,
    /// contentVisibilityAuto, opacityProperty, visibilityProperty; an absent
    /// member is undefined, its default false). Document::
    /// UpdateStyleAndLayoutTree runs through the Page's style door, then the
    /// DOM owner reads the element's LayoutObject, style chain and display
    /// locks.
    pub(super) fn PrepareCheckVisibility(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        if member != "checkVisibility" {
            return None;
        }
        let element = webapi_dom::geometry::ElementFor(&self.document, receiver)?;
        let flag = |index: usize| matches!(arguments.get(index), Some(HostValue::Boolean(true)));
        let options = dom::persistent_document::DOMCheckVisibilityOptions {
            check_opacity: flag(0) || flag(3),
            check_visibility_css: flag(1) || flag(4),
            content_visibility_auto: flag(2),
        };
        // The style update borrows the Document mutably: no Document borrow
        // is held across it.
        if let Some(update) = self.services.host.update_style.as_mut() {
            update(element.into());
        }
        let visible = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            document
                .FindNodeById(receiver)
                .is_some_and(|index| document.CheckVisibility(index, options))
        };
        Some(Box::new(move |_| Self::value(HostValue::Boolean(visible))))
    }

    /// DocumentOrShadowRoot.elementFromPoint / elementsFromPoint (generated
    /// host members of Document and ShadowRoot): TreeScope::ElementFromPoint
    /// / ElementsFromPoint (tree_scope.cc:268-282, 422-437). The Page's door
    /// checks PointInFrameContentIfVisible and hit-tests the frame's
    /// LayoutView (kReadOnly | kActive, list-based for elementsFromPoint);
    /// the DOM owner projects the hit nodes into this TreeScope
    /// (ElementForHitTest / ElementsFromHitTestResult).
    pub(super) fn PrepareElementFromPoint(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        let list_based = match member {
            "elementFromPoint" => false,
            "elementsFromPoint" => true,
            _ => return None,
        };
        // The receiver is the TreeScope's root: a Document or a ShadowRoot.
        let scope = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let index = document.FindNodeById(receiver)?;
            let is_tree_scope = document.Node(index).Type() == dom::DOMNodeType::kDocument
                || document.ShadowHost(index).is_some();
            if !is_tree_scope {
                return None;
            }
            index
        };
        let (Some(HostValue::Number(x)), Some(HostValue::Number(y))) =
            (arguments.first(), arguments.get(1))
        else {
            return Some(Box::new(|_| Self::type_error("Illegal invocation")));
        };
        let (x, y) = (*x, *y);
        // The hit test runs the lifecycle, which borrows the Document
        // mutably: no Document borrow is held across it.
        let hits = self
            .services
            .host
            .hit_test_point
            .as_mut()
            .and_then(|hit_test| hit_test(x, y, list_based));
        let result = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let element = |index: usize| {
                HostValue::Object(HostObjectRef {
                    id: document.Node(index).Id(),
                })
            };
            let nodes: Vec<usize> = hits
                .iter()
                .flatten()
                .filter_map(|&id| document.FindNodeById(id))
                .collect();
            if list_based {
                // ElementsFromPoint returns an empty list for a point
                // outside the visible frame content.
                HostValue::Array(match hits {
                    Some(_) => document
                        .TreeScopeElementsFromHitTestResult(scope, &nodes)
                        .into_iter()
                        .map(element)
                        .collect(),
                    None => Vec::new(),
                })
            } else {
                nodes
                    .first()
                    .and_then(|&node| document.TreeScopeElementForHitTest(scope, node))
                    .map_or(HostValue::Null(JavaScriptNull), element)
            }
        };
        Some(Box::new(move |_| Self::value(result)))
    }
}
