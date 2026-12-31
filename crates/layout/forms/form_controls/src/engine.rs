#![allow(non_snake_case)]

use foundation::MakeGarbageCollected;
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
use layout_style::style::style_difference::StyleDifference;
use std::sync::Arc;

use crate::editor::LayoutTextControlInnerEditor;
use crate::editor::{
    InnerEditorAddChild, InnerEditorAllowsInlineChildren, InnerEditorStyleDidChange,
};
use crate::editor_tree::RemoveInnerEditorChild;
use crate::multi_line::LayoutTextControlMultiLine;
use crate::single_line::LayoutTextControlSingleLine;
use crate::sizing::{ControlIntrinsicBlockSize, ControlIntrinsicInlineSize};

// cpp: layoutng_forms/assembly.cc:17-44
// Element::CreateLayoutObject for the form elements: the inner editor of a
// text control (TextControlInnerEditorElement), HTMLTextAreaElement and the
// text-field HTMLInputElement types, read under the TreeUpdate lease.
fn CreateFormsObject(
    creation: &LayoutObjectCreation<'_>,
    _style: &ComputedStyle,
) -> *mut LayoutObject {
    let _trace = browser_tracing::span("layout", concat!(env!("CARGO_PKG_NAME"), ".CreateObject"));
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
pub fn Register(registry: &mut LayoutRegistry, engine: Arc<dyn IFormLayoutEngine>) {
    registry.objects.forms = Some(engine);
}

#[derive(Default)]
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
        env!("CARGO_PKG_NAME")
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
