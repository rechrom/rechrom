#![allow(non_snake_case)]

use foundation::{
    HeapVector, Member, String as BlinkString, StringView, To,
};
use layout_base::internal::inline_item::{InlineItemType, InlineItems};
use layout_base::internal::inline_node::InlineNode;
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_input::LiveNode;
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::svg_character_data::SvgCharacterData;
use layout_base::internal::svg_inline_node_data::{SvgInlineNodeData, SvgTextContentRange};

// C++ ClampTo<float> compares the f64 input against f32 bounds before casting.
fn ClampToFloat(value: f64) -> f32 {
    if value >= f32::MAX as f64 {
        f32::MAX
    } else if value <= f32::MIN as f64 {
        f32::MIN
    } else {
        value as f32
    }
}

// SVGTextPositioningElement x/y/dx/dy/rotate and SVGTextContentElement
// textLength of one positioning scope (svg_text_layout_attributes_builder.cc
// reads them from the scope's element through GetNode()).
struct PositioningInput {
    svg_x: Vec<f64>,
    svg_y: Vec<f64>,
    svg_dx: Vec<f64>,
    svg_dy: Vec<f64>,
    svg_rotate: Vec<f64>,
    svg_text_length: Option<f64>,
}

impl PositioningInput {
    fn FromNode(node: Option<LiveNode<'_>>, missing: &'static str) -> Self {
        let node = node.filter(|node| node.IsElementNode()).expect(missing);
        Self {
            svg_x: node.SVGNumberList("x"),
            svg_y: node.SVGNumberList("y"),
            svg_dx: node.SVGNumberList("dx"),
            svg_dy: node.SVGNumberList("dy"),
            svg_rotate: node.SVGNumberList("rotate"),
            svg_text_length: node.SVGTextLength(),
        }
    }
}

struct PositioningScope {
    object: *const LayoutObject,
    input: PositioningInput,
    local_index: usize,
    start_index: u32,
}

// cpp: layoutng_svg/svg_text_layout_attributes_builder.h:31-74
pub struct SvgTextLayoutAttributesBuilder {
    block_flow: *mut LayoutBlockFlow,
    resolved: Vec<(u32, SvgCharacterData)>,
    ifc_text_content_offsets: Vec<u32>,
    text_length_range_list: HeapVector<SvgTextContentRange>,
    text_path_range_list: HeapVector<SvgTextContentRange>,
}

impl SvgTextLayoutAttributesBuilder {
    // cpp: layoutng_svg/svg_text_layout_attributes_builder.cc:15-16
    pub fn new(ifc: &InlineNode) -> Self {
        let block_flow = To::<LayoutBlockFlow>(ifc.AsLayoutInputNode().GetLayoutBox());
        Self {
            block_flow,
            resolved: Vec::new(),
            ifc_text_content_offsets: Vec::new(),
            text_length_range_list: HeapVector::new(),
            text_path_range_list: HeapVector::new(),
        }
    }

    // cpp: layoutng_svg/svg_text_layout_attributes_builder.cc:18-142
    pub fn Build(&mut self, text: &BlinkString, items: &InlineItems) {
        let root_data = PositioningInput::FromNode(
            unsafe { &*self.block_flow }.GetNode(),
            "SVG text metadata is missing",
        );
        let mut scopes = vec![PositioningScope {
            object: self.block_flow.cast(),
            input: root_data,
            local_index: 0,
            start_index: 0,
        }];
        let mut addressable_index = 0u32;
        let mut is_first_character = true;
        let mut in_text_path = false;
        let mut first_character_in_text_path = false;
        let mut text_path_start: Option<u32> = None;
        for item_member in items.iter() {
            let item = unsafe { &*item_member.Get() };
            let object = item.GetLayoutObject();
            if item.Type() == InlineItemType::kOpenTag {
                if unsafe { &*object }.IsSVGTextPath() {
                    assert!(!in_text_path);
                    in_text_path = true;
                    first_character_in_text_path = true;
                    text_path_start = Some(addressable_index);
                }
                if unsafe { &*object }.IsSVGTSpan() || unsafe { &*object }.IsSVGTextPath() {
                    let scope_data = PositioningInput::FromNode(
                        unsafe { &*object }.GetNode(),
                        "SVG positioning metadata is missing",
                    );
                    scopes.push(PositioningScope {
                        object,
                        input: scope_data,
                        local_index: 0,
                        start_index: addressable_index,
                    });
                }
                continue;
            }
            if item.Type() == InlineItemType::kCloseTag {
                if unsafe { &*object }.IsSVGTextPath() {
                    assert!(in_text_path);
                    let start = text_path_start.expect("SVG textPath start is missing");
                    in_text_path = false;
                    first_character_in_text_path = false;
                    if addressable_index != start {
                        self.text_path_range_list.push_back(SvgTextContentRange {
                            layout_object: Member::from_ptr(object),
                            start_index: start,
                            end_index: addressable_index - 1,
                        });
                    }
                    text_path_start = None;
                }
                if unsafe { &*object }.IsSVGTSpan() || unsafe { &*object }.IsSVGTextPath() {
                    assert!(scopes.len() > 1);
                    let scope = scopes.last().unwrap();
                    assert_eq!(scope.object, object);
                    let input = &scope.input;
                    if input.svg_text_length.is_some_and(|length| length > 0.0)
                        && addressable_index != scope.start_index
                    {
                        self.text_length_range_list.push_back(SvgTextContentRange {
                            layout_object: Member::from_ptr(object),
                            start_index: scope.start_index,
                            end_index: addressable_index - 1,
                        });
                    }
                    scopes.pop();
                }
                continue;
            }
            if item.Type() != InlineItemType::kText {
                continue;
            }
            let item_text =
                StringView::from_blink_string_range(text, item.StartOffset(), item.Length());
            let mut offset = 0u32;
            while offset < item.Length() {
                let mut character = SvgCharacterData::default();
                for scope in &scopes {
                    let input = &scope.input;
                    let index = scope.local_index;
                    if let Some(value) = input.svg_x.get(index) {
                        character.x = ClampToFloat(*value);
                    }
                    if let Some(value) = input.svg_y.get(index) {
                        character.y = ClampToFloat(*value);
                    }
                    if let Some(value) = input.svg_dx.get(index) {
                        character.dx = ClampToFloat(*value);
                    }
                    if let Some(value) = input.svg_dy.get(index) {
                        character.dy = ClampToFloat(*value);
                    }
                    if !input.svg_rotate.is_empty() {
                        let index = index.min(input.svg_rotate.len() - 1);
                        character.rotate = ClampToFloat(input.svg_rotate[index]);
                    }
                }
                character.anchored_chunk = character.HasX() || character.HasY();
                if first_character_in_text_path {
                    character.anchored_chunk = true;
                    first_character_in_text_path = false;
                }
                if is_first_character {
                    is_first_character = false;
                    character.anchored_chunk = true;
                    if unsafe { &*self.block_flow }.IsHorizontalWritingMode() && !character.HasX() {
                        character.x = 0.0;
                    }
                    if !unsafe { &*self.block_flow }.IsHorizontalWritingMode() && !character.HasY()
                    {
                        character.y = 0.0;
                    }
                }
                // Chromium svg_text_layout_attributes_builder.cc:210-213,
                // 373-387. A relative offset alone is a positioning update,
                // even when this character does not start an anchored chunk.
                if character.HasX()
                    || character.HasY()
                    || character.HasDx()
                    || character.HasDy()
                    || character.HasRotate()
                    || character.anchored_chunk
                {
                    self.resolved.push((addressable_index, character));
                    self.ifc_text_content_offsets
                        .push(item.StartOffset() + offset);
                }
                addressable_index += 1;
                for scope in &mut scopes {
                    scope.local_index += 1;
                }
                offset = item_text.NextCodePointOffset(offset);
            }
        }
        assert!(!in_text_path);
        assert!(text_path_start.is_none());
        assert_eq!(scopes.len(), 1);
        let root_input = &scopes[0].input;
        if root_input
            .svg_text_length
            .is_some_and(|length| length > 0.0)
            && addressable_index > 0
        {
            self.text_length_range_list.push_back(SvgTextContentRange {
                layout_object: Member::from_ptr(self.block_flow.cast()),
                start_index: 0,
                end_index: addressable_index - 1,
            });
        }
        debug_assert_eq!(self.resolved.len(), self.ifc_text_content_offsets.len());
    }

    // core/layout/svg/svg_text_layout_attributes_builder.cc:404-417.
    // Consume the per-pass buffers. Only FindSvgTextChunks needs the offsets.
    pub fn Finish(self, include_ifc_offsets: bool) -> super::SvgTextAttributesBuildResult {
        super::SvgTextAttributesBuildResult {
            data: SvgInlineNodeData {
                character_data_list: self.resolved,
                text_length_range_list: self.text_length_range_list,
                text_path_range_list: self.text_path_range_list,
                ..Default::default()
            },
            ifc_text_content_offsets: if include_ifc_offsets {
                self.ifc_text_content_offsets
            } else {
                Vec::new()
            },
        }
    }
}
