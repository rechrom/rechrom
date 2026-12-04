#![allow(non_camel_case_types)]

// The private node mirror. The LayoutTreeBuilder no longer constructs it:
// LayoutObjects read their real DOM node (`GetDOMNode`) and the attachment
// inputs the builder hands them (`LayoutObject::Attachment*`). What remains
// here is the vocabulary the last readers still name; the module is deleted
// with them.

use std::ops::{Deref, DerefMut};

use foundation::{gfx, LayoutUnit, Member, ScopedCSSName, String as BlinkString, Visitor};
use layout_style::style::computed_style::ComputedStyle as StyleComputedStyle;
use layout_style::style::computed_style_constants::PseudoId;

use super::layout_box::LayoutBox;
use super::layout_object::LayoutObject;
use super::scroll_types::ScrollOffset;

mod layout_invalidation_node_metadata_tree;

// cpp: layoutng/internal/layout_node_metadata.h:51-61
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementType {
    kElement,
    kMathMLElement,
    kMathMLRowElement,
    kMathMLFractionElement,
    kMathMLRadicalElement,
    kMathMLPaddedElement,
    kMathMLSpaceElement,
    kMathMLTokenElement,
    kMathMLOperatorElement,
    kMathMLScriptsElement,
    kMathMLUnderOverElement,
    kMathMLTableCellElement,
    kHTMLElement,
    kHTMLInputElement,
    kHTMLSelectElement,
    kHTMLTextAreaElement,
    kHTMLButtonElement,
    kHTMLFieldSetElement,
    kHTMLLegendElement,
    kHTMLOutputElement,
    kHTMLMarqueeElement,
    kHTMLDivElement,
    kSliderThumbElement,
    kTextControlInnerEditorElement,
    kSpinButtonElement,
    kHTMLFrameSetElement,
    kHTMLFrameElement,
    kHTMLAreaElement,
    kHTMLImageElement,
}

// cpp: layoutng/internal/layout_node_metadata.h:69-75
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeType {
    kElementNode = 1,
    kAttributeNode = 2,
    kTextNode = 3,
    kCdataSectionNode = 4,
    kProcessingInstructionNode = 7,
    kCommentNode = 8,
    kDocumentNode = 9,
    kDocumentTypeNode = 10,
    kDocumentFragmentPaintData = 11,
}

// cpp: layoutng/internal/layout_node_metadata.h:67-164
pub struct Node {
    input_tree_sealed_: bool,
    input_font_dirty_: bool,
    hit_test_node_owner_: Option<u64>,
    has_first_line_styles_: bool,
    first_line_style_: Member<StyleComputedStyle>,
    global_input_owner_: Member<Node>,
    control_host_: Member<Element>,
    implicit_anchor_: Member<Element>,
    ultimate_originating_element_: Member<Element>,
    generated_scroll_marker_group_: Member<Element>,
    viewport_defining_element_: Member<Element>,
    type_: NodeType,
    is_container_: bool,
    style_: Member<StyleComputedStyle>,
    layout_object_: Member<LayoutObject>,
    parent_: Member<ContainerNode>,
    previous_: Member<Node>,
    next_: Member<Node>,
}

#[allow(non_snake_case)]
impl Node {
    // cpp: layoutng/internal/layout_node_metadata.h:79-86
    pub fn getNodeType(&self) -> NodeType {
        self.type_
    }
    pub fn IsElementNode(&self) -> bool {
        self.type_ == NodeType::kElementNode
    }
    pub fn IsTextNode(&self) -> bool {
        self.type_ == NodeType::kTextNode
    }
    pub fn IsContainerNode(&self) -> bool {
        self.is_container_
    }
    pub fn IsDocumentNode(&self) -> bool {
        self.type_ == NodeType::kDocumentNode
    }
    pub fn InputTreeIsSealed(&self) -> bool {
        self.input_tree_sealed_
    }
    pub fn InputHasFirstLineStyles(&self) -> bool {
        self.GlobalInputOwner().has_first_line_styles_
    }
    pub fn InputFirstLineStyle(&self) -> *const StyleComputedStyle {
        self.first_line_style_.Get()
    }

    // cpp: layoutng/internal/layout_node_metadata.h:88-89
    pub fn IsMathMLElement(&self) -> bool {
        if !self.IsElementNode() {
            return false;
        }
        let kind = unsafe { &*(self as *const Node).cast::<Element>() }.GetElementType() as u8;
        kind >= ElementType::kMathMLElement as u8
            && kind <= ElementType::kMathMLTableCellElement as u8
    }
    pub fn IsHTMLElement(&self) -> bool {
        if !self.IsElementNode() {
            return false;
        }
        let kind = unsafe { &*(self as *const Node).cast::<Element>() }.GetElementType() as u8;
        kind >= ElementType::kHTMLElement as u8 && kind <= ElementType::kHTMLImageElement as u8
    }

    // cpp: layoutng/internal/layout_node_metadata.h:112-112
    pub fn HasTagName(&self, _tag: u8) -> bool {
        false
    }

    // cpp: layoutng/internal/layout_node_metadata.h:90-92
    pub fn OwnerShadowHost(&self) -> *mut Element {
        self.control_host_.Get()
    }
    pub fn IsInUserAgentShadowRoot(&self) -> bool {
        !self.control_host_.Get().is_null()
    }
    pub fn ImplicitAnchorElement(&self) -> *mut Element {
        self.implicit_anchor_.Get()
    }
    pub fn InputHitTestNodeOwner(&self) -> Option<u64> {
        self.hit_test_node_owner_
    }

    // cpp: layoutng/internal/layout_node_metadata.h:105-105
    pub fn InputViewportDefiningElement(&self) -> *mut Element {
        self.GlobalInputOwner().viewport_defining_element_.Get()
    }

    // cpp: layoutng/internal/layout_node_metadata.h:115-126
    pub fn GetComputedStyle(&self) -> *const StyleComputedStyle {
        self.style_.Get()
    }
    pub fn ComputedStyleRef(&self) -> &StyleComputedStyle {
        assert!(!self.style_.Get().is_null());
        unsafe { &*self.style_.Get() }
    }
    pub(crate) fn NeedsInputFontBinding(&self) -> bool {
        self.input_font_dirty_
    }
    pub fn GetLayoutObject(&self) -> *mut LayoutObject {
        self.layout_object_.Get()
    }
    pub fn SetLayoutObject(&mut self, object: *mut LayoutObject) {
        self.layout_object_ = Member::from_ptr(object);
    }

    // cpp: layoutng/internal/layout_node_metadata.h:137-140
    pub fn parentNode(&self) -> *mut ContainerNode {
        self.parent_.Get()
    }
    pub fn previousSibling(&self) -> *mut Node {
        self.previous_.Get()
    }
    pub fn nextSibling(&self) -> *mut Node {
        self.next_.Get()
    }

    pub fn UltimateOriginatingElement(&self) -> *mut Element {
        self.ultimate_originating_element_.Get()
    }
    pub fn GeneratedScrollMarkerGroup(&self) -> *mut Element {
        self.generated_scroll_marker_group_.Get()
    }

    // Document's current LayoutView is retained by the canonical global input
    // owner; this is identity, not another view/geometry representation.
    pub(crate) fn InputLayoutView(&self) -> *mut super::layout_view::LayoutView {
        foundation::DynamicTo::<super::layout_view::LayoutView>(
            self.GlobalInputOwner().GetLayoutObject(),
        )
    }
    fn GlobalInputOwner(&self) -> &Node {
        let owner = self.global_input_owner_.Get();
        if owner.is_null() {
            self
        } else {
            unsafe { &*owner }
        }
    }

    // cpp: layoutng/internal/layout_node_metadata.cc:81-83
    pub fn GetLayoutBox(&self) -> *mut LayoutBox {
        foundation::DynamicTo::<LayoutBox>(self.GetLayoutObject())
    }

    // cpp: layoutng/internal/layout_node_metadata.cc:191-200
    pub fn IsFirstLetterPseudoElement(&self) -> bool {
        self.ComputedStyleRef().StyleType() == PseudoId::kPseudoIdFirstLetter
    }
    // cpp: layoutng/internal/layout_node_metadata.cc:179-189
    pub fn Trace(&self, visitor: &mut Visitor) {
        visitor.Trace(&self.control_host_);
        visitor.Trace(&self.implicit_anchor_);
        visitor.Trace(&self.ultimate_originating_element_);
        visitor.Trace(&self.generated_scroll_marker_group_);
        visitor.Trace(&self.viewport_defining_element_);
        visitor.Trace(&self.global_input_owner_);
        visitor.Trace(&self.style_);
        visitor.Trace(&self.first_line_style_);
        visitor.Trace(&self.layout_object_);
        visitor.Trace(&self.parent_);
        visitor.Trace(&self.previous_);
        visitor.Trace(&self.next_);
    }
}

// The base member occupies offset zero, preserving the C++ upcast from a
// ContainerNode pointer to a Node pointer used by the tree links.
// cpp: layoutng/internal/layout_node_metadata.h:168-184
#[repr(C)]
pub struct ContainerNode {
    pub node: Node,
    first_child_: Member<Node>,
    last_child_: Member<Node>,
}

#[allow(non_snake_case)]
impl ContainerNode {
    // cpp: layoutng/internal/layout_node_metadata.h:170-171
    pub fn firstChild(&self) -> *mut Node {
        self.first_child_.Get()
    }
    pub fn lastChild(&self) -> *mut Node {
        self.last_child_.Get()
    }

    // cpp: layoutng/internal/layout_node_metadata.cc:217-221
    pub fn Trace(&self, visitor: &mut Visitor) {
        self.node.Trace(visitor);
        visitor.Trace(&self.first_child_);
        visitor.Trace(&self.last_child_);
    }
}

// The base Node is at offset zero, as with the C++ public inheritance.
// cpp: layoutng/internal/layout_node_metadata.h:255-264
#[repr(C)]
pub struct Text {
    pub node: Node,
    data_: BlinkString,
}

// C++ public inheritance keeps each base at offset zero. Deref exposes the
// inherited Node methods without copying them into every derived type.
// cpp: layoutng/internal/layout_node_metadata.h:168-186,255-264
impl Deref for ContainerNode {
    type Target = Node;
    fn deref(&self) -> &Node {
        &self.node
    }
}
impl DerefMut for ContainerNode {
    fn deref_mut(&mut self) -> &mut Node {
        &mut self.node
    }
}
impl Deref for Text {
    type Target = Node;
    fn deref(&self) -> &Node {
        &self.node
    }
}
impl DerefMut for Text {
    fn deref_mut(&mut self) -> &mut Node {
        &mut self.node
    }
}
const _: () = assert!(std::mem::offset_of!(ContainerNode, node) == 0);
const _: () = assert!(std::mem::offset_of!(Text, node) == 0);

// cpp: layoutng/internal/layout_node_metadata.h:266-274
// Kept: Blink DowncastTraits<T>::AllowFrom, one impl per node class.
#[allow(non_snake_case)]
pub trait NodeDowncast {
    fn AllowFrom(node: &Node) -> bool;
}
impl NodeDowncast for ContainerNode {
    fn AllowFrom(node: &Node) -> bool {
        node.IsContainerNode()
    }
}
impl NodeDowncast for Element {
    fn AllowFrom(node: &Node) -> bool {
        node.IsElementNode()
    }
}
impl NodeDowncast for Text {
    fn AllowFrom(node: &Node) -> bool {
        node.IsTextNode()
    }
}

#[allow(non_snake_case)]
impl Text {
    // cpp: layoutng/internal/layout_node_metadata.h:259-260
    pub fn data(&self) -> &BlinkString {
        &self.data_
    }

    pub fn length(&self) -> u32 {
        self.data_.length() as u32
    }
}

// Element and ContainerNode also begin with Node; source downcasts must
// validate NodeType and ElementType before converting a raw base pointer.
// cpp: layoutng/internal/layout_node_metadata.h:186-247
#[repr(C)]
pub struct Element {
    pub container: ContainerNode,
    element_type_: ElementType,
    is_form_control_element_: bool,
    remembered_inline_size_: Option<LayoutUnit>,
    remembered_block_size_: Option<LayoutUnit>,
    used_canvas_transform_: Option<gfx::Transform>,
    saved_layer_scroll_offset_: ScrollOffset,
    timeline_trigger_names_: Vec<Member<ScopedCSSName>>,
    active_transform_animations_: u8,
    may_be_implicit_anchor_: bool,
    // cpp: core/html/canvas/image_element_base.h (last_painted_image_id_).
    // ImagePainter updates it through the element while painting.
    last_painted_image_id_: std::cell::Cell<image_resource::PaintImageId>,
}

impl Element {
    /// ImageElementBase::last_painted_image_id_: store the id ImagePainter
    /// painted and return the previous one (image_element_base.cc:232-248).
    pub fn ReplaceLastPaintedImageId(
        &self,
        id: image_resource::PaintImageId,
    ) -> image_resource::PaintImageId {
        self.last_painted_image_id_.replace(id)
    }
}

// cpp: layoutng/internal/layout_node_metadata.h:186-247
impl Deref for Element {
    type Target = ContainerNode;
    fn deref(&self) -> &ContainerNode {
        &self.container
    }
}
impl DerefMut for Element {
    fn deref_mut(&mut self) -> &mut ContainerNode {
        &mut self.container
    }
}
const _: () = assert!(std::mem::offset_of!(Element, container) == 0);

// cpp: layoutng/internal/layout_node_metadata.h:267-271
impl foundation::DowncastFrom<Node> for ContainerNode {
    fn AllowFrom(node: &Node) -> bool {
        node.IsContainerNode()
    }
}

impl foundation::DowncastFrom<Node> for Element {
    fn AllowFrom(node: &Node) -> bool {
        node.IsElementNode()
    }
}

impl foundation::DowncastFrom<Node> for Text {
    fn AllowFrom(node: &Node) -> bool {
        node.IsTextNode()
    }
}

// cpp: layoutng/internal/layout_node_metadata.h:230-230
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformAnimation {
    kTransform,
    kTranslate,
    kRotate,
    kScale,
}

#[allow(non_snake_case)]
impl Element {
    // Derived metadata constructors select their C++ virtual identity through
    // these tags after the base Element constructor completes.
    pub(crate) fn set_runtime_identity(&mut self, kind: ElementType, form_control: bool) {
        self.element_type_ = kind;
        self.is_form_control_element_ = form_control;
    }

    // cpp: layoutng/internal/layout_node_metadata.h:189-192
    pub fn GetElementType(&self) -> ElementType {
        self.element_type_
    }
    pub fn IsFormControlElement(&self) -> bool {
        self.is_form_control_element_
    }
    pub fn GetUsedCanvasTransform(&self) -> Option<&gfx::Transform> {
        self.used_canvas_transform_.as_ref()
    }

    // cpp: layoutng/internal/layout_node_metadata.h:200-220
    pub fn SavedLayerScrollOffset(&self) -> ScrollOffset {
        self.saved_layer_scroll_offset_
    }
    pub fn SetSavedLayerScrollOffset(&mut self, offset: ScrollOffset) {
        self.saved_layer_scroll_offset_ = offset;
    }
    pub fn LastRememberedInlineSize(&self) -> Option<LayoutUnit> {
        self.remembered_inline_size_.clone()
    }
    pub fn LastRememberedBlockSize(&self) -> Option<LayoutUnit> {
        self.remembered_block_size_.clone()
    }
    pub fn InputMayBeImplicitAnchor(&self) -> bool {
        self.may_be_implicit_anchor_
    }
    pub fn InputTimelineTriggerNames(&self) -> &[Member<ScopedCSSName>] {
        &self.timeline_trigger_names_
    }

    // cpp: layoutng/internal/layout_node_metadata.cc:482-493
    pub fn HasActiveTransformAnimation(&self, property: TransformAnimation) -> bool {
        let index = property as u8;
        assert!(index < 4);
        self.active_transform_animations_ & (1 << index) != 0
    }
    pub fn SetActiveTransformAnimation(&mut self, property: TransformAnimation, active: bool) {
        let index = property as u8;
        assert!(index < 4);
        let mask = 1 << index;
        if active {
            self.active_transform_animations_ |= mask;
        } else {
            self.active_transform_animations_ &= !mask;
        }
    }

    // cpp: layoutng/internal/layout_node_metadata.cc:475-480
    pub fn Trace(&self, visitor: &mut Visitor) {
        self.container.Trace(visitor);
        visitor.Trace(&self.timeline_trigger_names_);
    }
}
