//! Chromium LayoutObject factory selection owned by tree invalidation.
//!
//! The factory dispatch is part of the update transaction: it materializes
//! invalidated nodes and keeps creation cost under an invalidation symbol.
//! It creates the object over the real DOM node it is handed
//! (`LayoutObjectCreation::node`) and reads element facts from the DOM under
//! the TreeUpdate lease, as Blink's `LayoutObject::CreateObject(Element*,
//! const ComputedStyle&)` and the `Element::CreateLayoutObject` overrides do.

#![allow(non_snake_case)]

use super::*;
use crate::internal::layout_object_factory_set::LayoutObjectCreation;

// cpp: layoutng/internal/boundary/layout_boundary.cc:567-693
#[inline(never)]
pub(crate) fn CreateLayoutObject(
    creation: &LayoutObjectCreation<'_>,
    style: &StyleComputedStyle,
    factories: &LayoutObjectFactorySet,
) -> *mut LayoutObject {
    let require = |factory: Option<LayoutObjectFactory>, capability: &str| {
        let Some(factory) = factory else {
            panic!("{capability} layout module is not installed");
        };
        let object = factory(creation, style);
        if object.is_null() {
            panic!("{capability} layout factory rejected its selected node");
        }
        object
    };

    if creation.kind == NodeKind::kText {
        // Text::CreateTextLayoutObject: a LayoutSVGInlineText inside SVG
        // text content, otherwise a LayoutText. The SVG text ancestor is the
        // LayoutSVGText the attachment already created above this text.
        let mut ancestor = creation.parent;
        while let Some(object) = unsafe { ancestor.as_ref() } {
            if object.IsSVGText() {
                return require(factories.svg, "svg");
            }
            ancestor = object.Parent() as *const LayoutObject;
        }
        return require(factories.inline_text, "inline");
    }

    let node = creation.node;
    if creation.parent.is_null() {
        if creation.kind != NodeKind::kBox || style.Display() != EDisplay::kBlock {
            panic!("Layout root must be a block box suitable for LayoutView");
        }
        return MakeGarbageCollected(LayoutView::new(node)) as *mut LayoutObject;
    }
    if style.StyleType() == PseudoId::kPseudoIdFirstLetter && !style.InitialLetter().IsNormal() {
        return MakeGarbageCollected(LayoutBlockFlow::new(node)) as *mut LayoutObject;
    }
    let live = creation.LiveNode();
    // VTTCueBox::CreateLayoutObject (vtt_cue_box.cc142-153). Region cues
    // keep the ordinary HTMLDivElement path; other cues always construct the
    // standard block-flow selected by their original source owner.
    if live.is_some_and(|node| {
        node.GetDocument()
            .VTTCueBoxForcesBlockFlowLayout(node.Index())
    }) {
        return MakeGarbageCollected(LayoutBlockFlow::new(node)) as *mut LayoutObject;
    }
    // TextControlInnerEditorElement::CreateLayoutObject
    // (text_control_inner_editor_element.cc): the inner editor element of a
    // text control host.
    if live.is_some_and(|node| {
        node.GetDocument()
            .TextControlInnerEditorHost(node.Index())
            .is_some()
    }) {
        return require(factories.forms, "forms");
    }
    match creation.kind {
        NodeKind::kLineBreak => return require(factories.inline_line_break, "inline"),
        NodeKind::kWordBreak => return require(factories.inline_word_break, "inline"),
        NodeKind::kListMarker => return require(factories.list, "list"),
        NodeKind::kReplaced | NodeKind::kFrame => {
            return require(factories.replaced, "replaced");
        }
        NodeKind::kFormControl => {
            let Some(factory) = factories.forms else {
                panic!("forms layout module is not installed");
            };
            let control = factory(creation, style);
            if !control.is_null() {
                return control;
            }
            // HTMLSelectElement::CreateLayoutObject (html_select_element.cc:
            // 511-528): a customizable (base-appearance) select takes its
            // style's object; otherwise a menu-list select is a
            // LayoutFlexibleBox and a list box a LayoutBlockFlow, whatever
            // its display.
            if let Some(select) = live.filter(|node| node.IsHTMLElement("select")) {
                if !select.SupportsBaseAppearance(style.EffectiveAppearance()) {
                    if select.UsesMenuList() {
                        return require(factories.flex, "flex");
                    }
                    return MakeGarbageCollected(LayoutBlockFlow::new(node)) as *mut LayoutObject;
                }
            }
            // RangeInputType::CreateLayoutObject (range_input_type.cc:291-294):
            // an <input type=range> is a LayoutFlexibleBox whatever its
            // display, so FlexLayoutAlgorithm's IsSlider branch
            // (flex_layout_algorithm.cc:2085-2089) owns its baseline.
            if live.is_some_and(|node| {
                node.IsHTMLElement("input") && node.InputType() == Some(dom_node::DOMInputType::kRange)
            }) {
                return require(factories.flex, "flex");
            }
        }
        NodeKind::kFieldset => return require(factories.forms, "forms"),
        NodeKind::kFrameSet => return require(factories.frameset, "frameset"),
        NodeKind::kSvgRoot
        | NodeKind::kSvgViewportContainer
        | NodeKind::kSvgGroup
        | NodeKind::kSvgHiddenContainer
        | NodeKind::kSvgResourceClipper
        | NodeKind::kSvgResourceMasker
        | NodeKind::kSvgResourceGradient
        | NodeKind::kSvgResourcePattern
        | NodeKind::kSvgResourceFilter
        | NodeKind::kSvgResourceMarker
        | NodeKind::kSvgForeignObject
        | NodeKind::kSvgText
        | NodeKind::kSvgInline
        | NodeKind::kSvgTSpan
        | NodeKind::kSvgTextPath
        | NodeKind::kSvgShape
        | NodeKind::kSvgImage => return require(factories.svg, "svg"),
        _ => {}
    }

    match style.Display() {
        EDisplay::kInline | EDisplay::kRuby | EDisplay::kRubyText => {
            require(factories.inline_box, "inline")
        }
        EDisplay::kBlock | EDisplay::kFlowRoot | EDisplay::kInlineBlock => {
            MakeGarbageCollected(LayoutBlockFlow::new(node)) as *mut LayoutObject
        }
        // cpp: layout_object.cc LayoutObject::CreateObject: list-item and the
        // flow-root list items go through CreateBlockFlowOrListItem;
        // inline-list-item is a LayoutInlineListItem (the list factory
        // selects it from the display).
        EDisplay::kListItem
        | EDisplay::kFlowRootListItem
        | EDisplay::kInlineFlowRootListItem
        | EDisplay::kInlineListItem => require(factories.list, "list"),
        EDisplay::kTable
        | EDisplay::kInlineTable
        | EDisplay::kTableRowGroup
        | EDisplay::kTableHeaderGroup
        | EDisplay::kTableFooterGroup
        | EDisplay::kTableRow
        | EDisplay::kTableColumnGroup
        | EDisplay::kTableColumn
        | EDisplay::kTableCell
        | EDisplay::kTableCaption => require(factories.table, "table"),
        // cpp: layout_object.cc LayoutObject::CreateObject: -webkit-box and
        // -webkit-inline-box are LayoutFlexibleBox, like flex / inline-flex.
        EDisplay::kFlex
        | EDisplay::kInlineFlex
        | EDisplay::kWebkitBox
        | EDisplay::kWebkitInlineBox => require(factories.flex, "flex"),
        EDisplay::kGrid | EDisplay::kInlineGrid => require(factories.grid, "grid"),
        EDisplay::kGridLanes | EDisplay::kInlineGridLanes => {
            require(factories.grid_lanes, "grid-lanes")
        }
        EDisplay::kMath | EDisplay::kBlockMath => require(factories.mathml, "mathml"),
        EDisplay::kBlockRuby => require(factories.block_ruby, "inline"),
        EDisplay::kLayoutCustom | EDisplay::kInlineLayoutCustom => {
            require(factories.custom, "custom")
        }
        // cpp: CreateObject returns nullptr for display:none / contents; the
        // LayoutTreeBuilder never asks for them.
        EDisplay::kNone | EDisplay::kContents => {
            panic!("Display value has no standalone source object")
        }
    }
}
