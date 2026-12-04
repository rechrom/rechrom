use crate::persistent_document::{DOMInputType, DOMNamespace, DOMNode};
use font_engine::text::implementation::character_break_iterator::LengthOfGraphemeCluster;
use font_engine::text::implementation::unicode_category::Category;
use foundation::{unicode, StringView};
use layout::values::{ComputedStyle, Display, ExtendedStyle, FrameDimension, FrameDimensionType, NodeKind, WhiteSpace};
use layout::object::LayoutObject;

// The attribute parsing and SVG shape geometry shared with Style's resource
// readers live with the node tree in `dom_node`.
pub(super) use dom_node::layout_mapping::svg_shape_data::{
    attribute, attribute_number, c_string_bytes, cpp_max, parse_c_double_prefix,
};
pub use dom_node::layout_mapping::SVGShapeDataForResourceNode;

unsafe extern "C" {
    pub(super) fn strtol(
        begin: *const std::ffi::c_char,
        end: *mut *mut std::ffi::c_char,
        base: std::ffi::c_int,
    ) -> std::ffi::c_long;
    fn strtoul(
        begin: *const std::ffi::c_char,
        end: *mut *mut std::ffi::c_char,
        base: std::ffi::c_int,
    ) -> std::ffi::c_ulong;
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:26-30
pub(super) fn lower_ascii(value: &str) -> String {
    value.to_ascii_lowercase()
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:43-63
pub(super) fn svg_number_list(element: &DOMNode, name: &str) -> Vec<f64> {
    let Some(input) = attribute(element, name) else {
        return Vec::new();
    };
    let mut cursor = 0;
    let mut values = Vec::new();
    while cursor < input.len() {
        while cursor < input.len()
            && (input.as_bytes()[cursor].is_ascii_whitespace() || input.as_bytes()[cursor] == b',')
        {
            cursor += 1;
        }
        if cursor == input.len() {
            break;
        }
        let Some((value, consumed)) = parse_c_double_prefix(&input[cursor..]) else {
            return Vec::new();
        };
        if !value.is_finite() {
            return Vec::new();
        }
        values.push(value);
        cursor += consumed;
    }
    values
}

// cpp: SVGElement::IsOutermostSVGSVGElement, core/svg/svg_element.cc:116-139
// (Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). This is a direct-parent
// test: an intervening SVG group is still inside the SVG coordinate system,
// whereas foreignObject and non-SVG parents establish an HTML/SVG boundary.
pub(super) fn svg_has_outermost_parent(parent: Option<(DOMNamespace, &str)>) -> bool {
    parent
        .is_none_or(|(namespace, name)| namespace != DOMNamespace::kSVG || name == "foreignObject")
}

// cpp: SVGTextPathElement::LayoutObjectIsNeeded, LayoutTreeBuilder::CreateLayoutObject,
// and LayoutSVGInline::IsChildAllowed at the pinned Chromium revision.
// Resolve DOM eligibility before requesting construction. Anchor inline objects
// delegate this child's admission to their actual layout parent; tspan/textPath
// and non-text containers reject it. Geometry availability is not eligibility.
pub(super) fn svg_text_path_layout_needed(
    parent_namespace: DOMNamespace,
    parent_name: &str,
    parent: &LayoutObject,
) -> bool {
    if parent_namespace != DOMNamespace::kSVG || !matches!(parent_name, "text" | "a") {
        return false;
    }
    let mut current = parent;
    loop {
        if current.IsSVGText() {
            return true;
        }
        if current.RuntimeClass()
            != layout::object::LayoutObjectClass::SvgInline
        {
            return false;
        }
        let Some(ancestor) = (unsafe { current.Parent().as_ref() }) else {
            return false;
        };
        current = ancestor;
    }
}


// cpp: dom_to_layout/layout_object_tree_builder.cc:780-806
pub(super) fn list_marker_style(item: &ComputedStyle) -> ComputedStyle {
    let mut marker = ComputedStyle::default();
    marker.svg_clip_resources = item.svg_clip_resources.clone();
    marker.display = Display::kInlineBlock;
    marker.direction = item.direction;
    marker.writing_mode = item.writing_mode;
    marker.paint.color = item.paint.color;
    marker.paint.visible = item.paint.visible;
    if let Some(extra) = &item.extended {
        let mut inherited = ExtendedStyle::default();
        inherited.font_size = extra.font_size;
        inherited.line_height = extra.line_height;
        inherited.line_height_percent = extra.line_height_percent;
        inherited.font_families = extra.font_families.clone();
        inherited.font_weight = extra.font_weight;
        inherited.font_italic = extra.font_italic;
        inherited.letter_spacing = extra.letter_spacing;
        inherited.word_spacing = extra.word_spacing;
        inherited.white_space = WhiteSpace::kPre;
        inherited.language = extra.language.clone();
        inherited.zoom = extra.zoom;
        inherited.effective_zoom = extra.effective_zoom;
        inherited.list_style_image = extra.list_style_image.clone();
        inherited.list_style_type = extra.list_style_type;
        inherited.list_style_position = extra.list_style_position;
        marker.extended = Some(inherited.into());
    }
    marker
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:63-75
pub(super) fn attribute_integer(element: &DOMNode, name: &str) -> Option<i32> {
    let value = attribute(element, name)?;
    let bytes = c_string_bytes(value);
    let begin = bytes.as_ptr().cast::<std::ffi::c_char>();
    let mut end = std::ptr::null_mut();
    let number = unsafe { strtol(begin, &mut end, 10) };
    let consumed = unsafe { end.offset_from(begin) } as usize;
    (consumed != 0 && bytes[consumed] == 0 && i32::try_from(number).is_ok())
        .then_some(number as i32)
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:78-89
pub(super) fn positive_attribute_integer(
    element: &DOMNode,
    name: &str,
    fallback: u32,
) -> u32 {
    let Some(value) = attribute(element, name) else {
        return fallback;
    };
    if value.is_empty() {
        return fallback;
    }
    let bytes = c_string_bytes(value);
    let begin = bytes.as_ptr().cast::<std::ffi::c_char>();
    let mut end = std::ptr::null_mut();
    let number = unsafe { strtoul(begin, &mut end, 10) };
    let consumed = unsafe { end.offset_from(begin) } as usize;
    if consumed == 0 || bytes[consumed] != 0 || number == 0 || number > 0x7fff_ffff {
        return fallback;
    }
    number as u32
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:91-100
pub(super) fn finite_attribute_number(element: &DOMNode, name: &str) -> Option<f64> {
    let value = attribute(element, name)?;
    if value.is_empty() {
        return None;
    }
    let (number, _) = parse_c_double_prefix(value)?;
    number.is_finite().then_some(number)
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:102-135
pub(super) fn frame_dimensions(element: &DOMNode, name: &str) -> Vec<FrameDimension> {
    let Some(input) = attribute(element, name) else {
        return Vec::new();
    };
    if input.is_empty() {
        return Vec::new();
    }
    let input = input.strip_suffix(',').unwrap_or(input);
    let mut dimensions = Vec::new();
    for token in input.split(',') {
        let token =
            token.trim_matches(|character| matches!(character, ' ' | '\t' | '\r' | '\n' | '\x0c'));
        if token.is_empty() {
            dimensions.push(FrameDimension::default());
            continue;
        }
        let r#type = if token.ends_with('*') {
            FrameDimensionType::kRelative
        } else if token.ends_with('%') {
            FrameDimensionType::kPercentage
        } else {
            FrameDimensionType::kAbsolute
        };
        let parsed = parse_c_double_prefix(token);
        let (value, parsed_type) = match parsed {
            Some((value, _)) if value.is_finite() && value >= 0.0 => (value, r#type),
            Some(_) => (0.0, r#type),
            None => (0.0, FrameDimensionType::kRelative),
        };
        dimensions.push(FrameDimension {
            value,
            r#type: parsed_type,
        });
    }
    dimensions
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:137-144
pub(super) fn frame_border(element: &DOMNode) -> Option<bool> {
    let value = lower_ascii(attribute(element, "frameborder")?);
    match value.as_str() {
        "no" | "0" => Some(false),
        "yes" | "1" => Some(true),
        _ => None,
    }
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:146-180
// Document::ControlValue is source-owned by dom and not yet translated; pass
// its result explicitly until that owner exists in Rust.
pub(super) fn range_value_ratio_from_control_value(
    node: &DOMNode,
    live_value: &str,
) -> f64 {
    let minimum_attribute = finite_attribute_number(node, "min");
    let value_attribute = finite_attribute_number(node, "value");
    let minimum = minimum_attribute.unwrap_or(0.0);
    let maximum = minimum.max(finite_attribute_number(node, "max").unwrap_or(100.0));
    if maximum == minimum {
        return 0.0;
    }

    let mut value = value_attribute.unwrap_or(minimum + (maximum - minimum) / 2.0);
    if !live_value.is_empty() {
        if let Some((parsed, consumed)) = parse_c_double_prefix(live_value) {
            if consumed == live_value.len() && parsed.is_finite() {
                value = parsed;
            }
        }
    }
    value = value.clamp(minimum, maximum);

    let any_step = attribute(node, "step").is_some_and(|step| lower_ascii(step) == "any");
    let step = finite_attribute_number(node, "step").unwrap_or(1.0);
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

// cpp: dom_to_layout/layout_object_tree_builder.cc:182-193

// cpp: dom_to_layout/layout_object_tree_builder.cc:195-224 (linear_svg_shape)
// and the shape branch of element_metadata_svg live in
// dom_node::layout_mapping::svg_shape_data, shared with Style's resources.

// cpp: dom_to_layout/layout_object_tree_builder.cc:302-308

// cpp: dom_to_layout/layout_object_tree_builder.cc:310-314

// cpp: dom_to_layout/layout_object_tree_builder.cc:316-356
// The live value is supplied by Document::ControlValue in C++; its translated
// dom owner will provide this argument when that package is connected.




// cpp: dom_to_layout/layout_object_tree_builder.cc:657-680
// The HTML branch of Element::CreateLayoutObject's class choice, read on the
// element: HTMLImageElement / ImageInputType select ordinary HTMLElement
// layout while their fallback content is active.
pub(super) fn element_kind_html(
    document: &crate::Document,
    index: usize,
    style: &ComputedStyle,
    source: Option<&layout_style::style::computed_style::ComputedStyle>,
) -> NodeKind {
    let node = document.Node(index);
    let image_input =
        node.Name() == "input" && document.InputType(index) == Some(DOMInputType::kImage);
    match node.Name() {
        "br" => return NodeKind::kLineBreak,
        "wbr" => return NodeKind::kWordBreak,
        "img" if document.HTMLImageUsesFallbackContent(index) => {}
        "img" | "canvas" | "video" | "audio" | "iframe" | "fencedframe" | "embed" | "object" => {
            return NodeKind::kReplaced;
        }
        "fieldset" => return NodeKind::kFieldset,
        "legend" => return NodeKind::kLegend,
        "input" if image_input && !document.ImageInputHasFallbackContent(index) => {
            return NodeKind::kReplaced;
        }
        "input" if image_input => {}
        "input" | "button" | "select" | "textarea" => return NodeKind::kFormControl,
        "frameset" => return NodeKind::kFrameSet,
        "frame" => return NodeKind::kFrame,
        "marquee" => return NodeKind::kMarquee,
        _ => {}
    }
    let list_item = source.map_or(style.display == Display::kListItem, |style| {
        matches!(
            style.Display(),
            foundation::EDisplay::kListItem
                | foundation::EDisplay::kInlineListItem
                | foundation::EDisplay::kFlowRootListItem
                | foundation::EDisplay::kInlineFlowRootListItem
        )
    });
    if list_item {
        return NodeKind::kListItem;
    }
    match node.Name() {
        "ruby" => NodeKind::kRuby,
        "rb" => NodeKind::kRubyBase,
        "rt" => NodeKind::kRubyAnnotation,
        _ => NodeKind::kBox,
    }
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:681-703
// The caller must select this branch using the source-owned DOM namespace.
pub(super) fn element_kind_mathml(node: &DOMNode) -> NodeKind {
    match node.Name() {
        "mfrac" => NodeKind::kMathFraction,
        "msqrt" => NodeKind::kMathSquareRoot,
        "mroot" => NodeKind::kMathRoot,
        "mpadded" => NodeKind::kMathPadded,
        "mspace" => NodeKind::kMathSpace,
        "mo" => NodeKind::kMathOperator,
        "mi" | "mn" | "mtext" | "ms" => NodeKind::kMathToken,
        "msub" => NodeKind::kMathSub,
        "msup" => NodeKind::kMathSup,
        "msubsup" => NodeKind::kMathSubSup,
        "munder" => NodeKind::kMathUnder,
        "mover" => NodeKind::kMathOver,
        "munderover" => NodeKind::kMathUnderOver,
        "mtd" => NodeKind::kMathTableCell,
        "mtable" => NodeKind::kMathTable,
        "mmultiscripts" => NodeKind::kMathMultiscripts,
        "mprescripts" => NodeKind::kMathPrescripts,
        "none" => NodeKind::kMathNone,
        "math" => NodeKind::kMathContainer,
        _ => NodeKind::kMathRow,
    }
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:808-856

// cpp: dom_to_layout/layout_object_tree_builder.cc:1428-1462

// cpp: dom_to_layout/layout_object_tree_builder.cc:853-864
pub(super) fn preserves_breaks(style: &ComputedStyle) -> bool {
    let Some(extra) = &style.extended else {
        return false;
    };
    matches!(
        extra.white_space,
        WhiteSpace::kPre
            | WhiteSpace::kPreLine
            | WhiteSpace::kPreWrap
            | WhiteSpace::kBreakSpaces
            | WhiteSpace::kPreserveBreaksNowrap
            | WhiteSpace::kBreakSpacesNowrap
    )
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:866-868
pub(super) fn contains_only_collapsible_whitespace(text: &str) -> bool {
    text.bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0c))
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:870-902

// cpp: dom_to_layout/layout_object_tree_builder.cc:904-912
fn first_letter_punctuation(character: i32) -> bool {
    let category = Category(character);
    matches!(
        category,
        unicode::kPunctuation_Open
            | unicode::kPunctuation_Close
            | unicode::kPunctuation_InitialQuote
            | unicode::kPunctuation_FinalQuote
            | unicode::kPunctuation_Other
    )
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:914-916
fn first_letter_punctuation_at(text: &StringView, offset: u32) -> bool {
    first_letter_punctuation(text.CodePointAt(offset))
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:918-918
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FirstLetterPunctuationState {
    NotSeen,
    Seen,
    Disallow,
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:920-954
pub(super) fn first_letter_length(
    text: &StringView,
    preserve_breaks: bool,
    punctuation: &mut FirstLetterPunctuationState,
) -> u32 {
    let mut length = 0;
    let text_length = text.length();
    if text_length == 0 {
        return 0;
    }
    let is_newline = |character: u16| character == 0x0a || character == 0x0d;
    let is_space = |character: u16| {
        (if preserve_breaks {
            !is_newline(character) && unicode::IsSpaceOrNewline(character)
        } else {
            unicode::IsSpaceOrNewline(character)
        }) || character == 0x00a0
    };
    if *punctuation == FirstLetterPunctuationState::NotSeen {
        while length < text_length && is_space(text.Span16()[length as usize]) {
            length += 1;
        }
        if length == text_length {
            return 0;
        }
    }
    let punctuation_start = length;
    while length < text_length && first_letter_punctuation_at(text, length) {
        length += LengthOfGraphemeCluster(text, length);
    }
    if length == text_length {
        if length > punctuation_start {
            *punctuation = FirstLetterPunctuationState::Seen;
        }
        return length;
    }
    *punctuation = FirstLetterPunctuationState::Disallow;
    if is_space(text.Span16()[length as usize]) || is_newline(text.Span16()[length as usize]) {
        return 0;
    }
    length += LengthOfGraphemeCluster(text, length);
    while length < text_length && first_letter_punctuation_at(text, length) {
        length += LengthOfGraphemeCluster(text, length);
    }
    length
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:1017-1021
pub(super) fn is_block_container_display(display: Display) -> bool {
    matches!(
        display,
        Display::kBlock
            | Display::kFlowRoot
            | Display::kListItem
            | Display::kTableCell
            | Display::kTableCaption
    )
}

// cpp: dom_to_layout/layout_object_tree_builder.cc:1167-1206

// cpp: SVGResources::UpdateEffects and StyleMaskSourceImage resource clients.
// These are resource bindings, not CSS inputs. Ordinary elements must not
// acquire the entire document's resource snapshot (or copy their style) just
// because some other element refers to an SVG resource. Keep the fixture-only
// path without a canonical source style conservative.

pub(super) fn needs_svg_filter_resources(
    style: &layout_style::style::computed_style::ComputedStyle,
) -> bool {
    style.Filter().HasReferenceFilter() || style.BackdropFilter().HasReferenceFilter()
}

pub(super) fn resolve_svg_clip_path(
    style: &mut ComputedStyle,
    source: &layout_style::style::computed_style::ComputedStyle,
    snapshot: &std::sync::Arc<layout::values::SvgClipResourceSnapshot>,
    scope: layout_style::style::reference_clip_path_operation::SvgClipResourceScope,
) {
    style.svg_clip_resources = svg_clip_resource_binding(source, snapshot, scope);
}

pub(super) fn svg_clip_resource_binding(
    style: &layout_style::style::computed_style::ComputedStyle,
    snapshot: &std::sync::Arc<layout::values::SvgClipResourceSnapshot>,
    scope: layout_style::style::reference_clip_path_operation::SvgClipResourceScope,
) -> layout::values::SvgClipResourceBinding {
    // Every native element retains its document/tree-scope resource identity.
    // Resource definitions need the generation even without their own IRI
    // properties, because source cycle caching belongs to the target owner.
    let _ = style;
    // This is a resource binding, not a second representation of clip-path.
    // Chromium ComputedStyle remains the sole owner of the actual operation.
    layout::values::SvgClipResourceBinding {
        snapshot: std::sync::Arc::clone(snapshot),
        scope,
    }
}
