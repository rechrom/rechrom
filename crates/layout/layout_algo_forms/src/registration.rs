#![allow(non_snake_case)]

use foundation::MakeGarbageCollected;
use layout_base::internal::algorithm_entry::LayoutAlgorithmEntryFor;
use layout_base::internal::layout_input::{DOMInputType, NodeKind};
use layout_base::internal::layout_object::LayoutObject;
use layout_base::internal::layout_object_factory_set::{
    IFormLayoutEngine, ILayoutObjectFactory, LayoutObjectCreation,
};
use layout_base::layout_registry::LayoutRegistry;
use layout_style::style::computed_style::ComputedStyle;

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
    registry.objects.forms = Some(std::sync::Arc::new(FormLayoutEngine));
    registry.objects.remove_inner_editor_child = Some(RemoveInnerEditorChild);
    registry.objects.inner_editor_allows_inline_children = Some(InnerEditorAllowsInlineChildren);
    registry.objects.inner_editor_add_child = Some(InnerEditorAddChild);
    registry.objects.inner_editor_style_did_change = Some(InnerEditorStyleDidChange);
    registry.objects.fieldset_add_child = Some(FieldsetAddChild);
    registry.objects.fieldset_inserted_into_tree = Some(FieldsetInsertedIntoTree);
    registry.objects.fieldset_update_anonymous_child_style =
        Some(FieldsetUpdateAnonymousChildStyle);
    registry.objects.fieldset_content_layout_box = Some(FieldsetContentLayoutBox);
    registry.objects.fieldset_scroll_width = Some(FieldsetScrollWidth);
    registry.objects.fieldset_scroll_height = Some(FieldsetScrollHeight);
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
    fn IntrinsicInlineSize(
        &self,
        control: &layout_base::internal::layout_box::LayoutBox,
    ) -> foundation::LayoutUnit {
        ControlIntrinsicInlineSize(control)
    }
    fn IntrinsicBlockSize(
        &self,
        control: &layout_base::internal::layout_box::LayoutBox,
        children_have_geometry: bool,
    ) -> foundation::LayoutUnit {
        ControlIntrinsicBlockSize(control, children_have_geometry)
    }
}
