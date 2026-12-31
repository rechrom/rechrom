#![allow(non_snake_case)]

use foundation::MakeGarbageCollected;
use layout_base::internal::algorithm_entry::LayoutAlgorithmEntryFor;
use layout_base::internal::layout_block_flow::LayoutBlockFlow;
use layout_base::internal::layout_box::LayoutBox;
use layout_base::internal::layout_input::{DOMInputType, NodeKind};
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object::StyleChangeContext;
use layout_base::internal::layout_object_factory_set::{
    IFormLayoutEngine, ILayoutObjectFactory, LayoutObjectCreation,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;
use layout_style::style::computed_style::ComputedStyleBuilder;
use layout_style::style::style_difference::StyleDifference;
use std::sync::Arc;

use crate::control_intrinsic_size::{ControlIntrinsicBlockSize, ControlIntrinsicInlineSize};
use crate::fieldset_layout_algorithm::FieldsetLayoutAlgorithm;
use crate::inner_editor_tree::RemoveInnerEditorChild;
use crate::layout_fieldset::{
    FieldsetAddChild, FieldsetContentLayoutBox, FieldsetInsertedIntoTree, FieldsetScrollHeight,
    FieldsetScrollWidth, FieldsetUpdateAnonymousChildStyle, LayoutFieldset,
};
use crate::layout_text_control_inner_editor::LayoutTextControlInnerEditor;
use crate::layout_text_control_inner_editor::{
    InnerEditorAddChild, InnerEditorAllowsInlineChildren, InnerEditorStyleDidChange,
};
use crate::layout_text_control_multi_line::LayoutTextControlMultiLine;
use crate::layout_text_control_single_line::LayoutTextControlSingleLine;

// cpp: layoutng_forms/assembly.cc:17-44
// Element::CreateLayoutObject for the form elements: the inner editor of a
// text control (TextControlInnerEditorElement), HTMLFieldSetElement,
// HTMLTextAreaElement and the text-field HTMLInputElement types, read on the
// real element under the TreeUpdate lease.
fn CreateFormsObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    let _trace = browser_tracing::span("layout", "layout_algo_forms.CreateObject");
    let node = creation.node;
    let live = creation.LiveNode();
    if live.is_some_and(|element| {
        element
            .GetDocument()
            .TextControlInnerEditorHost(element.Index())
            .is_some()
    }) {
        return MakeGarbageCollected(LayoutTextControlInnerEditor::new(node)).cast();
    }
    if creation.kind == NodeKind::kFieldset {
        return MakeGarbageCollected(LayoutFieldset::new(node)).cast();
    }
    assert_eq!(creation.kind, NodeKind::kFormControl);
    let Some(element) = live else {
        return std::ptr::null_mut();
    };
    if element.IsHTMLElement("textarea") {
        return MakeGarbageCollected(LayoutTextControlMultiLine::new(node)).cast();
    }
    if element.IsHTMLElement("input")
        && element
            .InputType()
            .is_some_and(DOMInputType::IsTextFieldInputType)
    {
        return MakeGarbageCollected(LayoutTextControlSingleLine::new(node)).cast();
    }
    std::ptr::null_mut()
}

// cpp: layoutng_forms/assembly.h:3-3
// cpp: layoutng_forms/assembly.cc:52-61
pub fn Register(registry: &mut LayoutRegistry) {
    registry.objects.forms = Some(Arc::new(FormLayoutEngine));
    registry.algorithms.fieldset = Some(LayoutAlgorithmEntryFor::<FieldsetLayoutAlgorithm>(
        "layout_algo_forms",
    ));
}

pub struct FormLayoutEngine;

impl ILayoutObjectFactory for FormLayoutEngine {
    fn Create(
        &self,
        creation: &LayoutObjectCreation<'_>,
        style: &ComputedStyle,
    ) -> *mut LayoutObject {
        CreateFormsObject(creation, style)
    }
}

impl IFormLayoutEngine for FormLayoutEngine {
    fn PerformanceOwner(&self) -> &'static str {
        "layout_algo_forms"
    }
    fn IntrinsicInlineSize(&self, control: &LayoutBox) -> foundation::LayoutUnit {
        ControlIntrinsicInlineSize(control)
    }
    fn IntrinsicBlockSize(
        &self,
        control: &LayoutBox,
        children_have_geometry: bool,
    ) -> foundation::LayoutUnit {
        ControlIntrinsicBlockSize(control, children_have_geometry)
    }
}
impl layout_base::internal::layout_object_factory_set::IInnerEditorLayout for FormLayoutEngine {
    fn RemoveInnerEditorChild(&self, editor: &mut LayoutBlockFlow, child: &mut LayoutObject) {
        RemoveInnerEditorChild(editor, child)
    }
    fn InnerEditorAllowsInlineChildren(&self, editor: &LayoutBlockFlow) -> bool {
        InnerEditorAllowsInlineChildren(editor)
    }
    fn InnerEditorAddChild(
        &self,
        editor: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        InnerEditorAddChild(editor, child, before)
    }
    fn InnerEditorStyleDidChange(
        &self,
        editor: &mut LayoutBlockFlow,
        difference: StyleDifference,
        old_style: *const ComputedStyle,
        new_style: &ComputedStyle,
        context: &StyleChangeContext,
    ) {
        InnerEditorStyleDidChange(editor, difference, old_style, new_style, context)
    }
}
impl layout_base::internal::layout_object_factory_set::IFieldsetLayout for FormLayoutEngine {
    fn FieldsetAddChild(
        &self,
        fieldset: &mut LayoutBlockFlow,
        child: *mut LayoutObject,
        before: *mut LayoutObject,
    ) {
        FieldsetAddChild(fieldset, child, before)
    }
    fn FieldsetInsertedIntoTree(&self, fieldset: &mut LayoutBlockFlow) {
        FieldsetInsertedIntoTree(fieldset)
    }
    fn FieldsetUpdateAnonymousChildStyle(
        &self,
        fieldset: &LayoutBlockFlow,
        child: *const LayoutObject,
        builder: &mut ComputedStyleBuilder,
    ) {
        FieldsetUpdateAnonymousChildStyle(fieldset, child, builder)
    }
    fn FieldsetContentLayoutBox(&self, fieldset: &mut LayoutBlockFlow) -> *mut LayoutBox {
        FieldsetContentLayoutBox(fieldset)
    }
    fn FieldsetScrollWidth(&self, fieldset: &LayoutBlockFlow) -> foundation::LayoutUnit {
        FieldsetScrollWidth(fieldset)
    }
    fn FieldsetScrollHeight(&self, fieldset: &LayoutBlockFlow) -> foundation::LayoutUnit {
        FieldsetScrollHeight(fieldset)
    }
}
