// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/layout/layout_object.h
// (LayoutObject::GetNode, `Member<Node> node_`), core/dom/node.h
// (getNodeType, IsElementNode, IsTextNode, IsDocumentNode, parentNode,
// previousSibling, nextSibling, firstChild, lastChild, GetLayoutObject,
// OwnerShadowHost, IsInShadowTree, IsInUserAgentShadowRoot, GetComputedStyle),
// core/dom/element.h (TagQName, HasTagName, FastGetAttribute,
// FastHasAttribute, GetElementRareData), core/dom/character_data.h (data),
// core/html/forms/html_form_control_element.h (IsFormControlElement).
//
//! `LiveNode`: Blink's `const Node&` as Layout reads it.
//!
//! Blink's LayoutObject holds `Member<Node> node_` and reads the node
//! directly (`GetNode()->...`). Rechrom's nodes live in the Document arena,
//! so a borrowed node is the pair (`&PersistentDocument`, arena index): every
//! read below is an O(1) arena or side-table lookup on the live owner. No
//! fact is copied. Layout obtains a `LiveNode` from its `dom_node::Node`
//! handle under the Document lease its lifecycle doors take.

use crate::element_rare_data::ElementRareData;
use crate::persistent_document::{
    DOMInputType, DOMNamespace, DOMNode, DOMNodeType, DOMShadowRootMode, PersistentDocument,
};
use layout_style::style::computed_style::ComputedStyle;

/// A borrowed live node: Blink's `Node&` read through its Document arena.
#[derive(Clone, Copy)]
pub struct LiveNode<'a> {
    document: &'a PersistentDocument,
    index: usize,
}

impl std::fmt::Debug for LiveNode<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LiveNode")
            .field("index", &self.index)
            .field("node", self.Data())
            .finish()
    }
}

impl PartialEq for LiveNode<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.document, other.document) && self.index == other.index
    }
}
impl Eq for LiveNode<'_> {}

impl PersistentDocument {
    /// The live node `node` names in this Document, or None when it belongs
    /// to another arena or is gone.
    pub fn GetLiveNode(&self, node: crate::Node) -> Option<LiveNode<'_>> {
        node.Index(self).map(|index| LiveNode {
            document: self,
            index,
        })
    }
    /// The live node at arena `index`.
    pub fn LiveNodeAt(&self, index: usize) -> LiveNode<'_> {
        debug_assert!(index < self.NodeCount());
        LiveNode {
            document: self,
            index,
        }
    }
}

impl crate::Node {
    /// Dereference the handle against its live Document (Blink's `*node`).
    pub fn Get(self, document: &PersistentDocument) -> Option<LiveNode<'_>> {
        document.GetLiveNode(self)
    }
}

impl<'a> LiveNode<'a> {
    // Identity.

    /// The owning Document arena (Node::GetDocument).
    pub fn GetDocument(self) -> &'a PersistentDocument {
        self.document
    }
    /// The node's arena index in its Document.
    pub fn Index(self) -> usize {
        self.index
    }
    /// The node's handle (Blink's `Node*`).
    pub fn Handle(self) -> crate::Node {
        self.document.NodeHandle(self.index)
    }
    /// DOMNode::Id: the node id, stable for the node's lifetime.
    pub fn Id(self) -> u64 {
        self.Data().Id()
    }
    /// The arena record itself, for DOM reads not yet named here.
    pub fn Data(self) -> &'a DOMNode {
        self.document.Node(self.index)
    }
    fn At(self, index: Option<usize>) -> Option<LiveNode<'a>> {
        index.map(|index| LiveNode {
            document: self.document,
            index,
        })
    }

    // Node type (node.h).

    pub fn getNodeType(self) -> DOMNodeType {
        self.Data().Type()
    }
    pub fn IsElementNode(self) -> bool {
        self.getNodeType() == DOMNodeType::kElement
    }
    pub fn IsTextNode(self) -> bool {
        self.getNodeType() == DOMNodeType::kText
    }
    pub fn IsDocumentNode(self) -> bool {
        self.getNodeType() == DOMNodeType::kDocument
    }
    pub fn IsDocumentFragment(self) -> bool {
        self.getNodeType() == DOMNodeType::kDocumentFragment
    }
    // Node::IsContainerNode: Document, DocumentFragment (and ShadowRoot) and
    // Element.
    pub fn IsContainerNode(self) -> bool {
        matches!(
            self.getNodeType(),
            DOMNodeType::kElement | DOMNodeType::kDocument | DOMNodeType::kDocumentFragment
        )
    }
    /// The Element handle when this is an element (DynamicTo<Element>).
    pub fn AsElement(self) -> Option<crate::Element> {
        self.document.ElementHandle(self.index)
    }

    // Tree (node.h).

    pub fn parentNode(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().Parent())
    }
    pub fn previousSibling(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().PreviousSibling())
    }
    pub fn nextSibling(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().NextSibling())
    }
    pub fn firstChild(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().Children().first().copied())
    }
    pub fn lastChild(self) -> Option<LiveNode<'a>> {
        self.At(self.Data().Children().last().copied())
    }
    // Node::ParentOrShadowHostElement.
    pub fn ParentOrShadowHostElement(self) -> Option<LiveNode<'a>> {
        self.At(self.document.ParentOrShadowHostElement(self.index))
    }
    // LayoutTreeBuilderTraversal::Parent (flat tree, layout-tree parent).
    pub fn LayoutTreeBuilderParent(self) -> Option<LiveNode<'a>> {
        self.At(self.document.LayoutTreeBuilderParent(self.index))
    }
    // Node::OwnerShadowHost.
    pub fn OwnerShadowHost(self) -> Option<LiveNode<'a>> {
        self.At(self.document.OwnerShadowHost(self.index))
    }
    pub fn IsInShadowTree(self) -> bool {
        self.document.IsInShadowTree(self.index)
    }
    // Node::IsInUserAgentShadowRoot: the containing ShadowRoot is a UA root.
    pub fn IsInUserAgentShadowRoot(self) -> bool {
        self.document
            .ContainingShadowRoot(self.index)
            .is_some_and(|root| {
                self.document.ShadowRootMode(root) == Some(DOMShadowRootMode::kUserAgent)
            })
    }
    pub fn isConnected(self) -> bool {
        self.document.IsConnectedToDocument(self.index)
    }

    // Element (element.h).

    pub fn Namespace(self) -> DOMNamespace {
        self.Data().Namespace()
    }
    /// Element::localName.
    pub fn LocalName(self) -> &'a str {
        self.Data().Name()
    }
    pub fn TagQName(self) -> &'a foundation::QualifiedName {
        self.Data().TagQName()
    }
    /// Element::HasTagName(QualifiedName) as (namespace, local name).
    pub fn HasTagName(self, namespace: DOMNamespace, local_name: &str) -> bool {
        self.Data().IsElement(local_name, namespace)
    }
    /// IsA<HTML{local_name}Element>.
    pub fn IsHTMLElement(self, local_name: &str) -> bool {
        self.Data().IsHTMLElement(local_name)
    }
    pub fn IsAnyHTMLElement(self) -> bool {
        self.IsElementNode() && self.Namespace() == DOMNamespace::kHTML
    }
    pub fn IsSVGElement(self) -> bool {
        self.IsElementNode() && self.Namespace() == DOMNamespace::kSVG
    }
    pub fn IsMathMLElement(self) -> bool {
        self.IsElementNode() && self.Namespace() == DOMNamespace::kMathML
    }
    /// Element::FastGetAttribute for a null-namespace attribute, without
    /// synchronizing a dirty style attribute (as FastGetAttribute does not).
    pub fn FastGetAttribute(self, local_name: &str) -> Option<&'a str> {
        self.Data()
            .FindAttributeWithoutUpdate(local_name)
            .map(|attribute| attribute.value.as_str())
    }
    pub fn FastHasAttribute(self, local_name: &str) -> bool {
        self.Data().FindAttributeWithoutUpdate(local_name).is_some()
    }
    /// Document::documentElement() == this.
    pub fn IsDocumentElement(self) -> bool {
        self.document.DocumentElement() == Some(self.index)
    }
    /// Document::body() == this.
    pub fn IsDocumentBody(self) -> bool {
        self.document.BodyElement() == Some(self.index)
    }
    /// ComputedStyle::IsRenderedInTopLayer(element): the element (or its
    /// ::backdrop) is in Document::TopLayerElements and rendered there.
    pub fn IsRenderedInTopLayer(self) -> bool {
        self.document.IsRenderedInTopLayer(self.index)
    }
    /// Element::GetElementRareData.
    pub fn GetElementRareData(self) -> Option<&'a ElementRareData> {
        self.Data().GetElementRareData()
    }
    /// Element::EnsureElementRareData; only elements.
    pub fn EnsureElementRareData(self) -> &'a ElementRareData {
        self.Data().EnsureElementRareData()
    }

    // CharacterData (character_data.h).

    /// CharacterData::data.
    pub fn data(self) -> &'a str {
        self.Data().Data()
    }
    pub fn DataUTF16(self) -> &'a [u16] {
        self.document.CharacterDataUTF16Slice(self.index)
    }

    // Style (node.h GetComputedStyle; the ComputedStyle owner the Element
    // stores, which the LayoutObject shares).

    pub fn GetComputedStyle(self) -> Option<&'a ComputedStyle> {
        self.document
            .ResolvedStyleFor(self.index)
            .and_then(|style| style.ComputedStyle())
    }

    // Layout (node.h Node::GetLayoutObject, as the opaque slot layout_base
    // types).

    pub fn LayoutObjectSlot(self) -> &'a crate::element_rare_data::LayoutObjectSlot {
        self.Data().LayoutObjectSlot()
    }

    // Display locking (core/display_lock).

    /// Element::GetDisplayLockContext's ShouldLayoutChildren /
    /// ShouldPrePaintChildren / ShouldPaintChildren facts, read live; None
    /// when the element has no DisplayLockContext.
    pub fn DisplayLockContentState(self) -> Option<crate::node_layout_facts::ContentLockState> {
        if !self.IsElementNode() {
            return None;
        }
        self.document.DisplayLockContentState(self.index)
    }
    /// LayoutObject::ClearNeedsLayoutWithoutPaintInvalidation's blocked
    /// branch (layout_object.h:4139-4150) on the element's
    /// DisplayLockContext: `children_need_layout` false is
    /// NotifyChildLayoutWasBlocked; true records that the LayoutObject still
    /// NeedsLayout(). No-op without a context.
    pub fn NotifyDisplayLockChildLayoutWasBlocked(self, children_need_layout: bool) {
        if self.IsElementNode() {
            self.document
                .NotifyDisplayLockChildLayoutWasBlocked(self.index, children_need_layout);
        }
    }
    /// LayoutBox::UpdateAfterLayout -> DisplayLockContext::DidLayoutChildren
    /// (layout_box.cc:1172-1178). No-op without a context.
    pub fn NotifyDisplayLockDidLayoutChildren(self) {
        if self.IsElementNode() {
            self.document.DidLayoutDisplayLockChildren(self.index);
        }
    }

    // Form controls, images and media (html/).

    /// HTMLFormControlElement::IsFormControlElement.
    pub fn IsFormControlElement(self) -> bool {
        self.document.IsFormControlElement(self.index)
    }
    /// HTMLInputElement::FormControlType as the normalized input type.
    pub fn InputType(self) -> Option<DOMInputType> {
        self.document.InputType(self.index)
    }
    /// HTMLInputElement::RatioValue (html_input_element.cc) for a range
    /// input: RangeInputType's StepRange::ProportionFromValue over the
    /// clamped, step-aligned live value (range_input_type.cc,
    /// step_range.cc). The min/max/step/value attributes are read live; the
    /// live value is Document::ControlValue.
    pub fn RatioValue(self) -> f64 {
        let number = |name: &str| {
            let value = self.FastGetAttribute(name)?;
            if value.is_empty() {
                return None;
            }
            let (number, _) =
                crate::layout_mapping::svg_shape_data::parse_c_double_prefix(value)?;
            number.is_finite().then_some(number)
        };
        let minimum_attribute = number("min");
        let value_attribute = number("value");
        let minimum = minimum_attribute.unwrap_or(0.0);
        let maximum = minimum.max(number("max").unwrap_or(100.0));
        if maximum == minimum {
            return 0.0;
        }
        let mut value = value_attribute.unwrap_or(minimum + (maximum - minimum) / 2.0);
        let live_value = self.document.ControlValue(self.index);
        if !live_value.is_empty() {
            if let Some((parsed, consumed)) =
                crate::layout_mapping::svg_shape_data::parse_c_double_prefix(&live_value)
            {
                if consumed == live_value.len() && parsed.is_finite() {
                    value = parsed;
                }
            }
        }
        value = value.clamp(minimum, maximum);
        let any_step = self
            .FastGetAttribute("step")
            .is_some_and(|step| step.eq_ignore_ascii_case("any"));
        let step = number("step").unwrap_or(1.0);
        if !any_step && step > 0.0 {
            let step_base = minimum_attribute.unwrap_or(value_attribute.unwrap_or(0.0));
            let rounded = step_base + ((value - step_base) / step).round() * step;
            let adjusted = if rounded > maximum {
                rounded - step
            } else if rounded < minimum {
                rounded + step
            } else {
                rounded
            };
            if adjusted >= minimum && adjusted <= maximum {
                value = adjusted;
            }
        }
        ((value - minimum) / (maximum - minimum)).clamp(0.0, 1.0)
    }
    /// HTMLImageElement::SetBestFitURLAndDPRFromImageCandidate
    /// (html_image_element.cc:285-307). This inverse density belongs to
    /// the element, even when several candidates share the same resource.
    pub fn ImageDevicePixelRatio(self) -> f32 {
        self.GetDocument()
            .ResponsiveImageSelectionFor(self.Index())
            .and_then(|selection| selection.density)
            .filter(|density| *density >= 0.0)
            .map_or(1.0, |density| 1.0 / density as f32)
    }

    pub fn IsHTMLImageElement(self) -> bool {
        self.IsHTMLElement("img")
    }
    pub fn IsHTMLFieldSetElement(self) -> bool {
        self.IsHTMLElement("fieldset")
    }
    pub fn IsHTMLBodyElement(self) -> bool {
        self.IsHTMLElement("body")
    }
    pub fn IsHTMLHtmlElement(self) -> bool {
        self.IsHTMLElement("html")
    }
    pub fn IsMediaElement(self) -> bool {
        self.document.IsMediaElement(self.index)
    }
    pub fn IsVideoElement(self) -> bool {
        self.document.IsVideoElement(self.index)
    }
    /// Element::RegionCaptureCropId (element_rare_data_vector.h).
    pub fn RegionCaptureCropId(self) -> Option<[u64; 2]> {
        self.Data().RegionCaptureCropId()
    }

    // LB-2 S1: editing, text-control, replaced and scroll reads.

    /// The editing_utilities.cc facts of this node (IsEditable,
    /// EditingIgnoresContent, IsTextControl, GetShadowRoot()->IsUserAgent,
    /// TreeScope), computed live by the Document.
    pub fn EditingNodeFacts(self) -> crate::node_layout_facts::EditingNodeFacts {
        self.document.EditingNodeFacts(self.index)
    }

    /// Element::IsReplacedElementRespectingCSSOverflow (element.cc:13896-13910
    /// and its HTMLImageElement, HTMLCanvasElement, HTMLVideoElement,
    /// HTMLFrameOwnerElement, HTMLPlugInElement and SVGSVGElement overrides).
    pub fn IsReplacedElementRespectingCSSOverflow(self) -> bool {
        if !self.IsElementNode() {
            return false;
        }
        match self.Namespace() {
            DOMNamespace::kHTML => match self.LocalName() {
                "img" => !self.document.HTMLImageUsesFallbackContent(self.index),
                "canvas" | "video" | "frame" | "iframe" | "fencedframe" | "embed" | "object" => {
                    true
                }
                _ => false,
            },
            // SVGSVGElement::IsOutermostSVGSVGElement, not a <use> instance.
            DOMNamespace::kSVG => {
                self.LocalName() == "svg"
                    && self.document.CorrespondingSVGElement(self.index).is_none()
                    && self.parentNode().is_some_and(|parent| {
                        !parent.IsDocumentNode()
                            && (parent.Namespace() != DOMNamespace::kSVG
                                || parent.LocalName() == "foreignObject")
                    })
            }
            _ => false,
        }
    }

    /// Element::MayBeImplicitAnchor: an element another element names as
    /// its implicit anchor (popover / customizable select).
    pub fn MayBeImplicitAnchor(self) -> bool {
        self.document
            .PopupLifecycleState()
            .may_be_implicit_anchors
            .contains(&self.Id())
    }

    /// The text control's inner container element
    /// (LayoutTextControlSingleLine::ContainerElement, the
    /// kIdTextFieldContainer UA part), when this is a text control host.
    pub fn TextControlContainerElement(self) -> Option<LiveNode<'a>> {
        self.At(self.document.TextControlContainerElement(self.index))
    }

    /// TextControlElement::PlaceholderElement (text_control_element.h).
    pub fn TextControlPlaceholderElement(self) -> Option<LiveNode<'a>> {
        self.At(self.document.TextControlPlaceholderElement(self.index))
    }

    /// The canvas-drawn element's used canvas transform (canvas
    /// drawElementImage), when ElementCanvasTransform is enabled.
    pub fn UsedCanvasTransform(self) -> Option<&'a gfx::Transform> {
        self.document.UsedCanvasTransformForLayout(self.index)
    }

    // LB-2 S3: the element facts the Layout algorithms read through
    // `GetNode()` (layout_algo_*). Each block cites its Blink accessor; the
    // parsing lives in `html_parser_idioms` and `svg_element_layout`.

    /// HTMLTableCellElement::colSpan (html_table_cell_element.cc) or
    /// MathMLTableCellElement::colSpan (mathml_table_cell_element.cc); None
    /// for any other node (LayoutTableCell::ParseColSpanFromDOM).
    pub fn colSpan(self) -> Option<u32> {
        let name = if self.IsHTMLElement("td") || self.IsHTMLElement("th") {
            "colspan"
        } else if self.HasTagName(DOMNamespace::kMathML, "mtd") {
            "columnspan"
        } else {
            return None;
        };
        Some(
            self.FastGetAttribute(name)
                .and_then(|value| {
                    crate::html_parser_idioms::ParseHTMLClampedNonNegativeInteger(
                        value,
                        kMinColSpan,
                        kMaxColSpan,
                    )
                })
                .unwrap_or(kDefaultColSpan),
        )
    }

    /// HTMLTextAreaElement::cols (html_text_area_element.cc ParseAttribute:
    /// a positive non-negative integer, else kDefaultCols = 20).
    pub fn cols(self) -> Option<u32> {
        self.IsHTMLElement("textarea")
            .then(|| self.PositiveIntegerAttribute("cols", 20))
    }

    /// ListItemOrdinal's explicit value: HTMLLIElement::ParseValue
    /// (html_li_element.cc) sets it when `value` parses as an HTML integer.
    pub fn ExplicitListItemValue(self) -> Option<i32> {
        if !self.IsHTMLElement("li") {
            return None;
        }
        self.FastGetAttribute("value")
            .and_then(crate::html_parser_idioms::ParseHTMLInteger)
    }

    /// FileInputType::UploadButton (file_input_type.cc): the file input's
    /// UA-shadow upload button.
    pub fn FileUploadButton(self) -> Option<LiveNode<'a>> {
        self.At(self.document.FileUploadButtonElement(self.index))
    }

    /// HTMLInputElement::files (html_input_element.cc); None for other nodes.
    pub fn files(self) -> Option<std::rc::Rc<fileapi::FileList>> {
        self.document.InputFiles(self.index)
    }

    /// HTMLFormControlElement::GetAutofillState
    /// (html_form_control_element.h).
    pub fn GetAutofillState(self) -> crate::persistent_document::DOMAutofillState {
        self.document.AutofillState(self.index)
    }

    /// Element::GetPseudoElement(pseudo_id) (element.cc).
    pub fn GetPseudoElement(
        self,
        pseudo_id: layout_style::style::computed_style_constants::PseudoId,
    ) -> Option<LiveNode<'a>> {
        self.At(self.document.GeneratedPseudoElement(self.index, pseudo_id))
    }

    /// FileInputType's "No file chosen" label (IDS_FORM_FILE_NO_FILE_LABEL
    /// as the embedder localized it), when the input owns one.
    pub fn InputFileNoFileLabel(self) -> Option<&'a str> {
        self.document.InputFileNoFileLabel(self.index)
    }

    /// HTMLOListElement::IsReversed (html_olist_element.h): the `reversed`
    /// attribute is present.
    pub fn IsReversed(self) -> bool {
        self.IsHTMLElement("ol") && self.FastHasAttribute("reversed")
    }

    /// LayoutTreeBuilderTraversal::FirstChild (layout_tree_builder_traversal.cc),
    /// including pseudo elements in their layout order.
    pub fn LayoutTreeBuilderFirstChild(self) -> Option<LiveNode<'a>> {
        self.At(self.document.LayoutTreeBuilderFirstChild(self.index))
    }
    /// LayoutTreeBuilderTraversal::LastChild.
    pub fn LayoutTreeBuilderLastChild(self) -> Option<LiveNode<'a>> {
        self.At(self.document.LayoutTreeBuilderLastChild(self.index))
    }
    /// LayoutTreeBuilderTraversal::NextSibling.
    pub fn LayoutTreeBuilderNextSibling(self) -> Option<LiveNode<'a>> {
        self.At(self.document.LayoutTreeBuilderNextSibling(self.index))
    }
    /// LayoutTreeBuilderTraversal::PreviousSibling.
    pub fn LayoutTreeBuilderPreviousSibling(self) -> Option<LiveNode<'a>> {
        self.At(self.document.LayoutTreeBuilderPreviousSibling(self.index))
    }
    /// LayoutTreeBuilderTraversal::Parent (not LayoutParent: display:contents
    /// ancestors are not skipped).
    pub fn LayoutTreeBuilderTraversalParent(self) -> Option<LiveNode<'a>> {
        self.At(self.document.LayoutTreeBuilderTraversalParent(self.index))
    }

    /// The media UA child class (MediaControlsElement, TextTrackContainer,
    /// the remoting / picture-in-picture interstitials) LayoutMedia lays out.
    pub fn MediaChildKind(self) -> Option<crate::node_layout_facts::MediaChildKind> {
        self.document.MediaChildKindForLayout(self.index)
    }

    /// HTMLOListElement's explicit start (html_olist_element.cc
    /// ParseAttribute: has_explicit_start_ when `start` parses as an HTML
    /// integer); None without one.
    pub fn OrderedListStart(self) -> Option<i32> {
        if !self.IsHTMLElement("ol") {
            return None;
        }
        self.FastGetAttribute("start")
            .and_then(crate::html_parser_idioms::ParseHTMLInteger)
    }

    // A positive HTML non-negative integer attribute, else `fallback`
    // (HTMLTextAreaElement cols/rows, HTMLInputElement size).
    fn PositiveIntegerAttribute(self, name: &str, fallback: u32) -> u32 {
        self.FastGetAttribute(name)
            .and_then(crate::html_parser_idioms::ParseHTMLNonNegativeInteger)
            .filter(|value| *value > 0 && *value <= i32::MAX as u32)
            .unwrap_or(fallback)
    }

    /// HTMLTableCellElement::rowSpan or MathMLTableCellElement::rowSpan;
    /// None for any other node (LayoutTableCell::ParseRowSpanFromDOM).
    pub fn rowSpan(self) -> Option<u32> {
        if !(self.IsHTMLElement("td")
            || self.IsHTMLElement("th")
            || self.HasTagName(DOMNamespace::kMathML, "mtd"))
        {
            return None;
        }
        Some(
            self.FastGetAttribute("rowspan")
                .and_then(|value| {
                    crate::html_parser_idioms::ParseHTMLClampedNonNegativeInteger(
                        value,
                        kMinRowSpan,
                        kMaxRowSpan,
                    )
                })
                .unwrap_or(kDefaultRowSpan),
        )
    }

    /// HTMLTextAreaElement::rows (kDefaultRows = 2).
    pub fn rows(self) -> Option<u32> {
        self.IsHTMLElement("textarea")
            .then(|| self.PositiveIntegerAttribute("rows", 2))
    }

    /// HTMLInputElement::size (html_input_element.cc ParseAttribute: a
    /// positive non-negative integer, else kDefaultSize = 20).
    pub fn size(self) -> Option<u32> {
        self.IsHTMLElement("input")
            .then(|| self.PositiveIntegerAttribute("size", 20))
    }

    /// HTMLInputElement::GetSizeWithDecoration (html_input_element.cc:
    /// 1281-1283): the preferred size in characters and whether the text
    /// field's decoration (the inner spin button) adds to it. The
    /// InputTypeView default is `size()` without decoration
    /// (input_type_view.cc:52-55); NumberInputType overrides it
    /// (number_input_type.cc:190-221). None for a non-input.
    pub fn GetSizeWithDecoration(self) -> Option<(i32, bool)> {
        const kDefaultSize: i32 = 20; // html_input_element.cc kDefaultSize.
        let size = self.size()? as i32;
        if self.InputType() != Some(DOMInputType::kNumber) {
            return Some((size, false));
        }
        Some(NumberInputTypeGetSizeWithDecoration(self, kDefaultSize))
    }

    /// TextFieldInputType::GetSpinButtonElement (text_field_input_type.cc):
    /// the text field's UA-shadow inner spin button.
    pub fn SpinButtonElement(self) -> Option<LiveNode<'a>> {
        self.At(self.document.TextFieldSpinButton(self.index))
    }

    /// HTMLTableColElement::span (html_table_col_element.cc ParseAttribute);
    /// None for any other node (LayoutTableColumn::UpdateFromElement).
    pub fn span(self) -> Option<u32> {
        if !(self.IsHTMLElement("col") || self.IsHTMLElement("colgroup")) {
            return None;
        }
        Some(
            self.FastGetAttribute("span")
                .filter(|value| !value.is_empty())
                .and_then(|value| {
                    crate::html_parser_idioms::ParseHTMLClampedNonNegativeInteger(
                        value,
                        kMinColSpan,
                        kMaxColSpan,
                    )
                })
                .unwrap_or(kDefaultColSpan),
        )
    }

    /// SVGSVGElement::CurrentTranslate (svg_svg_element.cc).
    pub fn SVGCurrentTranslate(self) -> [f32; 2] {
        self.document.SVGCurrentTranslate(self.index)
    }

    /// The direct feImage children's SVGFEImageElement::TargetElement of an
    /// SVGFilterElement (LayoutSVGResourceFilter::FindCycleFromSelf).
    pub fn SVGFilterImageTargets(self) -> Vec<LiveNode<'a>> {
        crate::svg_element_layout::SVGFilterImageTargets(self.document, self.index)
            .into_iter()
            .map(|index| self.document.LiveNodeAt(index))
            .collect()
    }

    /// Whether the `<svg>` is a nested viewport (LayoutSVGViewportContainer)
    /// rather than the outermost root (SVGElement::IsOutermostSVGSVGElement).
    pub fn SVGIsNestedViewport(self) -> bool {
        crate::svg_element_layout::IsNestedSVGViewport(self.document, self.index)
    }

    /// SVGTextContentElement::lengthAdjust()->CurrentEnumValue() ==
    /// kSVGLengthAdjustSpacingAndGlyphs.
    pub fn SVGLengthAdjustIsSpacingAndGlyphs(self) -> bool {
        crate::svg_element_layout::SVGLengthAdjustIsSpacingAndGlyphs(self.Data())
    }

    /// The SVGLength container sizes Style resolved for the element.
    pub fn SVGLengthContainerSizes(
        self,
    ) -> Option<layout_style::css::css_to_length_conversion_data::ContainerSizes> {
        self.Data().SVGLengthContainerSizes()
    }

    /// SVGMarkerElement's refX/refY/markerWidth/markerHeight SVGLengths.
    pub fn SVGMarkerLengthValues(
        self,
    ) -> std::sync::Arc<layout_style::css::svg_length_value::SVGMarkerLengthValues> {
        self.Data().SVGMarkerLengthValues()
    }

    /// SVGFilterElement / SVGFilterPrimitiveStandardAttributes x, y, width
    /// and height SVGLengths; None for other elements.
    pub fn SVGRegionLengthValues(
        self,
    ) -> Option<std::sync::Arc<layout_style::css::svg_length_value::SVGRegionLengthValues>> {
        self.Data().SVGRegionLengthValues()
    }

    /// SVGMarkerElement::orientType / orientAngle.
    pub fn SVGMarkerOrient(self) -> crate::svg_element_layout::SVGMarkerOrientValue {
        crate::svg_element_layout::SVGMarkerOrient(self.Data())
    }

    /// SVGSVGElement intrinsic sizing for LayoutSVGRoot (width/height in px
    /// and the aspect ratio, after the document's SVGViewSpec); None for
    /// other elements.
    pub fn SVGNaturalSizing(self) -> Option<crate::svg_element_layout::SVGNaturalSizing> {
        crate::svg_element_layout::SVGViewBoxAndNaturalSizing(self.document, self.index)
            .map(|(_, sizing)| sizing)
    }

    /// SVGNumberList attribute (SVGTextPositioningElement x/y/dx/dy/rotate);
    /// empty when absent or invalid.
    pub fn SVGNumberList(self, name: &str) -> Vec<f64> {
        crate::svg_element_layout::SVGNumberList(self.Data(), name)
    }

    /// SVGGeometryElement::pathLength as authored (non-negative, finite).
    pub fn SVGPathLength(self) -> Option<f32> {
        crate::svg_element_layout::SVGPathLength(self.Data())
    }

    /// The OriginatingTreeScope an SVG resource reference of this element
    /// resolves in (SVGTreeScopedResources of the element's TreeScope; a use
    /// instance resolves in its corresponding element's scope).
    pub fn SVGResourceScope(
        self,
    ) -> layout_style::style::reference_clip_path_operation::SvgClipResourceScope {
        self.document.SVGResourceScope(self.index)
    }

    /// LocalSVGResource::Target (core/svg/svg_resource.cc:215-226,
    /// SVGURIReference::ObserveTarget): `TreeScope::getElementById(id)` in
    /// `scope`, read live. None when `scope` names another Document, the
    /// scope root is gone or no element has the id.
    pub fn SVGResourceTarget(
        self,
        scope: layout_style::style::reference_clip_path_operation::SvgClipResourceScope,
        id: &str,
    ) -> Option<LiveNode<'a>> {
        if scope.document_id != self.document.ArenaId() {
            return None;
        }
        let root = self.document.FindNodeById(scope.tree_scope_id)?;
        self.document
            .FindElementByIdInTreeScope(root, id)
            .map(|index| self.document.LiveNodeAt(index))
    }

    /// SVGPatternElement's PatternAttributes::PatternContentElement (with
    /// href inheritance), read live from the DOM: the content element's node
    /// id. SVGPatternElement::CollectPatternAttributes
    /// (svg_pattern_element.cc:194-260) walks the href chain in the
    /// element's OriginatingTreeScope; the first pattern with children
    /// supplies the content. A circular chain or a non-pattern target ends
    /// the walk without content.
    pub fn SVGPatternContentTarget(self) -> Option<u64> {
        let mut current = self;
        let mut visited = std::collections::HashSet::new();
        loop {
            if !visited.insert(current.index)
                || !self
                    .document
                    .Node(current.index)
                    .IsElement("pattern", DOMNamespace::kSVG)
            {
                return None;
            }
            if current.firstChild().is_some() {
                return Some(current.Id());
            }
            let fragment = current
                .FastGetAttribute("href")
                .or_else(|| current.FastGetAttribute("xlink:href"))
                .map(str::trim)
                .and_then(|reference| reference.strip_prefix('#'))
                .filter(|id| !id.is_empty())?;
            current = current.SVGResourceTarget(current.SVGResourceScope(), fragment)?;
        }
    }

    /// The SVG basic shape or path geometry of an SVGGeometryElement
    /// (SVGGeometryElement::AsPath inputs); None for other elements or an
    /// unparsable path or points list.
    pub fn SVGShapeData(self) -> Option<paint_input_types::layout_input::SvgShapeData> {
        let mut shape = None;
        crate::layout_mapping::svg_shape_data::UpdateSVGShapeData(self.Data(), &mut shape);
        shape
    }

    /// SVGTextContentElement::textLength as authored (finite).
    pub fn SVGTextLength(self) -> Option<f64> {
        crate::svg_element_layout::FiniteAttributeNumber(self.Data(), "textLength")
    }

    /// SVGTextPathElement's referenced path, startOffset and side.
    pub fn SVGTextPathLayoutPath(self) -> Option<crate::svg_element_layout::SVGTextPathGeometry> {
        crate::svg_element_layout::SVGTextPathLayoutPath(self.document, self.index)
    }

    /// SVGUseElement's instance status (svg_use_element.cc); None while the
    /// instance tree is unbuilt.
    pub fn SVGUseInstanceStatus(self) -> Option<crate::persistent_document::SVGUseInstanceStatus> {
        self.document.AttachedSVGUseInstanceStatus(self.index)
    }

    /// SVGSVGElement::CurrentViewBox with CurrentPreserveAspectRatio and
    /// ViewBoxToViewTransform, or SVGMarkerElement's viewBox; None without a
    /// valid viewBox.
    pub fn SVGViewBox(self) -> Option<paint_input_types::layout_input::SvgViewBoxData> {
        crate::svg_element_layout::SVGViewBoxAndNaturalSizing(self.document, self.index)
            .and_then(|(view_box, _)| view_box)
    }

    /// A nested `<svg>` viewport SVGLength attribute (x, y, width, height);
    /// None when absent.
    pub fn SVGViewportLength(
        self,
        name: &str,
    ) -> Option<crate::svg_element_layout::SVGViewportLengthValue> {
        self.FastGetAttribute(name)
            .map(crate::svg_element_layout::SVGViewportLength)
    }

    /// TextControlElement::InnerEditorElement (text_control_element.cc).
    pub fn TextControlInnerEditorElement(self) -> Option<LiveNode<'a>> {
        self.At(self.document.TextControlInnerEditorElement(self.index))
    }
}

// LB-2 S2: editing reads for core/layout (core/editing/editing_utilities.cc).
impl<'a> LiveNode<'a> {
    /// EditingIgnoresContent(node) (editing_utilities.cc:1887-1908).
    pub fn EditingIgnoresContent(self) -> bool {
        self.document.EditingIgnoresContent(self.index)
    }
    /// IsEditable(node) (editing_utilities.cc:224-287).
    pub fn IsEditable(self) -> bool {
        self.document.IsEditableForEditing(self.index)
    }
    /// IsRootEditableElement(node) (editing_utilities.cc): an editable
    /// element whose parent is absent, not an editable element, or which is
    /// the document's body.
    pub fn IsRootEditableElement(self) -> bool {
        self.IsElementNode()
            && self.IsEditable()
            && (self.IsDocumentBody()
                || self
                    .parentNode()
                    .is_none_or(|parent| !parent.IsElementNode() || !parent.IsEditable()))
    }
}

// LB-2 S2: anchor and region facts for core/layout (core/dom/element.h).
impl<'a> LiveNode<'a> {
    /// Element::GetTrackedElementSubRects (element_rare_data_vector.h).
    pub fn TrackedElementSubRects(
        self,
    ) -> &'a [paint_input_types::layout_input::TrackedElementSubRect] {
        self.Data().TrackedElementSubRects()
    }
}

// LB-2 S2: UA shadow and form-control reads for core/layout (core/dom,
// core/html/forms).
impl<'a> LiveNode<'a> {
    /// IsTextControl (text_control_element.h): an HTMLTextAreaElement or an
    /// HTMLInputElement whose type is a text field.
    pub fn IsTextControl(self) -> bool {
        self.IsHTMLElement("textarea")
            || self
                .InputType()
                .is_some_and(DOMInputType::IsTextFieldInputType)
    }
    /// Element::ShadowPseudoId (element.h): the UA shadow part name
    /// (`-webkit-slider-thumb`, `-webkit-input-placeholder`, ...).
    pub fn ShadowPseudoId(self) -> Option<&'a str> {
        self.document.ShadowPseudoId(self.index)
    }
    /// Element::SupportsBaseAppearance (element.h): HTMLSelectElement's
    /// base-appearance support; the DOM records no other element's opt-in,
    /// so every other element answers the Element default, false.
    pub fn SupportsBaseAppearance(self, appearance: foundation::AppearanceValue) -> bool {
        self.IsHTMLElement("select")
            && self.document.SelectSupportsBaseAppearance(self.index, appearance)
    }
    /// HTMLSelectElement::UsesMenuList (html_select_element.h); false for
    /// other elements.
    pub fn UsesMenuList(self) -> bool {
        self.IsHTMLElement("select") && self.document.SelectUsesMenuList(self.index)
    }
    /// HTMLSelectElement::IsMultiple (html_select_element.h).
    pub fn IsMultipleSelect(self) -> bool {
        self.IsHTMLElement("select") && self.document.SelectIsMultiple(self.index)
    }
    /// HTMLSelectElement::ListBoxSize (html_select_element.cc:211-217): the
    /// size attribute when at least 1, else kDefaultListBoxSize (4).
    pub fn SelectListBoxSize(self) -> u32 {
        const K_DEFAULT_LIST_BOX_SIZE: u32 = 4;
        let specified_size = if self.IsHTMLElement("select") {
            self.document.SelectSize(self.index)
        } else {
            0
        };
        if specified_size >= 1 {
            specified_size
        } else {
            K_DEFAULT_LIST_BOX_SIZE
        }
    }
    /// HTMLSelectElement::GetListItems (html_select_element.h): the option,
    /// optgroup and hr list items, in list order.
    pub fn SelectListItems(self) -> Vec<LiveNode<'a>> {
        if !self.IsHTMLElement("select") {
            return Vec::new();
        }
        self.document
            .SelectCollection(self.index)
            .ListItemNodeIds()
            .iter()
            .filter_map(|&id| self.At(self.document.FindNodeById(id)))
            .collect()
    }
    /// HTMLSelectElement::length(): the option list's size.
    pub fn SelectLength(self) -> usize {
        if !self.IsHTMLElement("select") {
            return 0;
        }
        self.document.SelectOptionNodeIds(self.index).len()
    }
    /// HTMLSelectElement::GetOptionList (html_select_element.h) mapped to
    /// HTMLOptionElement::TextIndentedToRespectGroupLabel
    /// (html_option_element.cc:526-531), in option-list order.
    pub fn SelectOptionTextsIndentedToRespectGroupLabel(self) -> Vec<std::rc::Rc<[u16]>> {
        if !self.IsHTMLElement("select") {
            return Vec::new();
        }
        self.document
            .SelectOptionNodeIds(self.index)
            .into_iter()
            .filter_map(|id| self.document.FindNodeById(id))
            .map(|option| self.document.OptionTextIndentedToRespectGroupLabel(option))
            .collect()
    }
    /// HTMLSelectElement::InnerElement (html_select_element.cc): the
    /// menulist's UA-shadow inner element.
    pub fn SelectInnerElement(self) -> Option<LiveNode<'a>> {
        if !self.IsHTMLElement("select") {
            return None;
        }
        self.At(self.document.SelectInnerElement(self.index))
    }
}

// LB-2 S2: replaced-element reads for core/layout (core/dom/element.cc).
impl<'a> LiveNode<'a> {
}

// LB-2 S2: pseudo-element reads for core/layout (core/dom/pseudo_element.h).
impl<'a> LiveNode<'a> {
    /// Node::IsPseudoElement.
    pub fn IsPseudoElement(self) -> bool {
        self.document.PseudoElementFacts(self.index).is_some()
    }
    /// Node::GetPseudoId (node.h): the PseudoElement's own id
    /// (kPseudoIdScrollMarkerGroupBefore / After, not the styling alias);
    /// kPseudoIdNone for any other node.
    pub fn GetPseudoId(self) -> layout_style::style::computed_style_constants::PseudoId {
        self.document.PseudoElementFacts(self.index).map_or(
            layout_style::style::computed_style_constants::PseudoId::kPseudoIdNone,
            |facts| facts.pseudo_id,
        )
    }
    /// Node::IsScrollMarkerGroupPseudoElement (node.h).
    pub fn IsScrollMarkerGroupPseudoElement(self) -> bool {
        use layout_style::style::computed_style_constants::PseudoId;
        matches!(
            self.GetPseudoId(),
            PseudoId::kPseudoIdScrollMarkerGroupBefore | PseudoId::kPseudoIdScrollMarkerGroupAfter
        )
    }
    /// PseudoElement::UltimateOriginatingElement (pseudo_element.cc): the
    /// first originating element that is not itself a pseudo-element; None
    /// for a node that is not a pseudo-element.
    pub fn UltimateOriginatingElement(self) -> Option<LiveNode<'a>> {
        let mut facts = self.document.PseudoElementFacts(self.index)?;
        loop {
            let origin = facts.originating_element;
            match self.document.PseudoElementFacts(origin) {
                Some(next) => facts = next,
                None => return self.At(Some(origin)),
            }
        }
    }
}
// html_table_cell_element.h / html_table_col_element.h span bounds.
const kDefaultColSpan: u32 = 1;
const kMinColSpan: u32 = 1;
const kMaxColSpan: u32 = 1000;
const kDefaultRowSpan: u32 = 1;
const kMinRowSpan: u32 = 0;
const kMaxRowSpan: u32 = 65534;

// number_input_type.cc:61-73 RealNumberRenderSize.
#[derive(Clone, Copy)]
struct RealNumberRenderSize {
    size_before_decimal_point: u32,
    size_after_decimal_point: u32,
}
impl RealNumberRenderSize {
    fn Max(self, other: Self) -> Self {
        Self {
            size_before_decimal_point: self
                .size_before_decimal_point
                .max(other.size_before_decimal_point),
            size_after_decimal_point: self
                .size_after_decimal_point
                .max(other.size_after_decimal_point),
        }
    }
}

// number_input_type.cc:75-98 CalculateRenderSize.
fn CalculateRenderSize(
    value: foundation::number_conversion::decimal::Decimal,
) -> RealNumberRenderSize {
    debug_assert!(value.IsFinite());
    // String::Number(value.Value().Coefficient()).length().
    let size_of_digits = value.Value().Coefficient().to_string().len() as u32;
    let size_of_sign = u32::from(value.IsNegative());
    let exponent = value.Exponent();
    if exponent >= 0 {
        return RealNumberRenderSize {
            size_before_decimal_point: size_of_sign + size_of_digits,
            size_after_decimal_point: 0,
        };
    }
    let size_before_decimal_point = exponent + size_of_digits as i32;
    if size_before_decimal_point > 0 {
        // In case of "123.456"
        return RealNumberRenderSize {
            size_before_decimal_point: size_of_sign + size_before_decimal_point as u32,
            size_after_decimal_point: size_of_digits - size_before_decimal_point as u32,
        };
    }
    // In case of "0.00012345"
    const kSizeOfZero: u32 = 1;
    let number_of_zero_after_decimal_point = (-size_before_decimal_point) as u32;
    RealNumberRenderSize {
        size_before_decimal_point: size_of_sign + kSizeOfZero,
        size_after_decimal_point: number_of_zero_after_decimal_point + size_of_digits,
    }
}

// number_input_type.cc:190-221 NumberInputType::GetSizeWithDecoration.
fn NumberInputTypeGetSizeWithDecoration(input: LiveNode<'_>, default_size: i32) -> (i32, bool) {
    use foundation::number_conversion::decimal::Decimal;
    use foundation::number_conversion::double_conversion::ChromiumDoubleConversion;
    use foundation::number_conversion::dtoa::DoubleToStringConverter;
    let preferred_size = default_size;

    let step_string = input.FastGetAttribute("step").unwrap_or("");
    if step_string.eq_ignore_ascii_case("any") {
        return (preferred_size, false);
    }

    let formatter = DoubleToStringConverter::new(std::rc::Rc::new(ChromiumDoubleConversion));
    let parse = |value: Option<&str>, fallback: Decimal| {
        crate::html_parser_idioms::ParseToDecimalForNumberType(
            value.unwrap_or(""),
            fallback,
            &formatter,
        )
    };
    let minimum = parse(input.FastGetAttribute("min"), Decimal::Nan());
    if !minimum.IsFinite() {
        return (preferred_size, false);
    }

    let maximum = parse(input.FastGetAttribute("max"), Decimal::Nan());
    if !maximum.IsFinite() {
        return (preferred_size, false);
    }

    let step = parse(Some(step_string), Decimal::FromInt(1));
    debug_assert!(step.IsFinite());

    let size = CalculateRenderSize(minimum)
        .Max(CalculateRenderSize(maximum).Max(CalculateRenderSize(step)));

    let preferred_size = size.size_before_decimal_point
        + size.size_after_decimal_point
        + u32::from(size.size_after_decimal_point != 0);
    (preferred_size as i32, true)
}