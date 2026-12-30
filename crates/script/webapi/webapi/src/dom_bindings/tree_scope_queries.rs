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

    /// Document.caretRangeFromPoint (a generated host member of Document;
    /// document.cc Document::caretRangeFromPoint): the Page's
    /// HitTestInDocument position (`caret_position_point`), then
    /// CreateRangeAdjustedToTreeScope: a position inside a shadow tree is
    /// replaced by the position before its shadow host in this Document,
    /// and the answer is a new collapsed Range there (null without one).
    pub(super) fn PrepareCaretRangeFromPoint(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        if member != "caretRangeFromPoint" {
            return None;
        }
        {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let index = document.FindNodeById(receiver)?;
            if document.Node(index).Type() != dom::DOMNodeType::kDocument {
                return None;
            }
        }
        // optional long x = 0, optional long y = 0 (ToInt32 truncation).
        let coordinate = |index: usize| match arguments.get(index) {
            Some(HostValue::Number(value)) if value.is_finite() => value.trunc(),
            _ => 0.0,
        };
        let (x, y) = (coordinate(0), coordinate(1));
        // The hit test runs the lifecycle, which borrows the Document
        // mutably: no Document borrow is held across it.
        let position = self
            .services
            .host
            .caret_position_point
            .as_mut()
            .and_then(|caret_position| caret_position(x, y));
        let adjusted = position.and_then(|(node, offset)| {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let index = document.FindNodeById(node)?;
            // TreeScope::AncestorInThisScope: climb shadow roots to the
            // Document's tree scope.
            let mut ancestor = index;
            while let Some(root) = document.ContainingShadowRoot(ancestor) {
                ancestor = document.ShadowHost(root)?;
            }
            if ancestor == index {
                return Some((node, offset));
            }
            let parent = document.Node(ancestor).Parent()?;
            let child_index = document
                .Node(parent)
                .Children()
                .iter()
                .position(|&child| child == ancestor)?;
            Some((document.Node(parent).Id(), child_index))
        });
        let Some((container, offset)) = adjusted else {
            return Some(Box::new(|_| Self::value(HostValue::Null(JavaScriptNull))));
        };
        // Range::Create(document, position, position).
        let created = self.DOMArea().CreateCollapsedRange(container, offset);
        Some(Box::new(move |_| created))
    }

    /// Document.caretPositionFromPoint (a generated host member of
    /// Document; Document::caretPositionFromPoint, document.cc:2072-2107):
    /// the Page's HitTestInDocument position (`caret_position_point`). A
    /// position in a text control's inner editor keeps the text control as
    /// its anchor; an anchor inside a shadow tree not listed in
    /// `options.shadowRoots` climbs to its shadow host, and the position
    /// becomes the one before that host (Position::InParentBeforeNode). The
    /// answer is a new CaretPosition there, or null.
    pub(super) fn PrepareCaretPositionFromPoint(
        &mut self,
        receiver: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostContinuation> {
        if member != "caretPositionFromPoint" {
            return None;
        }
        {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let index = document.FindNodeById(receiver)?;
            if document.Node(index).Type() != dom::DOMNodeType::kDocument {
                return None;
            }
        }
        // float x, float y.
        let coordinate = |index: usize| match arguments.get(index) {
            Some(HostValue::Number(value)) if value.is_finite() => *value,
            _ => 0.0,
        };
        let (x, y) = (coordinate(0), coordinate(1));
        // CaretPositionFromPointOptions.shadowRoots.
        let shadow_roots: Vec<u64> = match arguments.get(2) {
            Some(HostValue::Record(fields)) => fields
                .iter()
                .filter(|(name, _)| name == "shadowRoots")
                .flat_map(|(_, value)| match value {
                    HostValue::Array(items) => items
                        .iter()
                        .filter_map(|item| match item {
                            HostValue::Object(object) => Some(object.id),
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                    _ => Vec::new(),
                })
                .collect(),
            _ => Vec::new(),
        };
        // The hit test runs the lifecycle, which borrows the Document
        // mutably: no Document borrow is held across it.
        let position = self
            .services
            .host
            .caret_position_point
            .as_mut()
            .and_then(|caret_position| caret_position(x, y));
        let adjusted = position.and_then(|(node, offset)| {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let index = document.FindNodeById(node)?;
            let mut anchor = webapi_dom::caret_position::EnclosingTextControl(document, index)
                .map_or(index, |(host, _)| host);
            let mut adjust = false;
            while let Some(root) = document.ContainingShadowRoot(anchor) {
                if shadow_roots.contains(&document.Node(root).Id()) {
                    break;
                }
                anchor = document.ShadowHost(root)?;
                adjust = true;
            }
            if !adjust {
                return Some((node, offset));
            }
            let parent = document.Node(anchor).Parent()?;
            let child_index = document
                .Node(parent)
                .Children()
                .iter()
                .position(|&child| child == anchor)?;
            Some((document.Node(parent).Id(), child_index))
        });
        let Some((container, offset)) = adjusted else {
            return Some(Box::new(|_| Self::value(HostValue::Null(JavaScriptNull))));
        };
        let created = self.DOMArea().CreateCaretPosition(container, offset);
        Some(Box::new(move |_| created))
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
            if list_based {
                // An absent hit list is outside the visible frame. An empty
                // list inside it still needs TreeScope's root fallback.
                HostValue::Array(match hits {
                    Some(ids) => {
                        let mut nodes = Vec::with_capacity(ids.len());
                        for id in ids {
                            if let Some(node) = document.FindNodeById(id) {
                                nodes.push(node);
                            }
                        }
                        document
                            .TreeScopeElementsFromHitTestResult(scope, &nodes)
                            .into_iter()
                            .map(element)
                            .collect()
                    }
                    None => Vec::new(),
                })
            } else {
                hits.and_then(|ids| ids.into_iter().find_map(|id| document.FindNodeById(id)))
                    .and_then(|node| document.TreeScopeElementForHitTest(scope, node))
                    .map_or(HostValue::Null(JavaScriptNull), element)
            }
        };
        Some(Box::new(move |_| Self::value(result)))
    }
}
