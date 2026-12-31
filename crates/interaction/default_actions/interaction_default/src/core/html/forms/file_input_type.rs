//! FileInputType view over the frame's installed picker.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! third_party/blink/renderer/core/html/forms/file_input_type.cc.
use super::html_input_element::HTMLInputElement;
use super::input_type::{InputType, Type};
use super::input_type_view::InputTypeView;
use super::keyboard_clickable_input_type_view::KeyboardClickableInputTypeView;
use crate::default_actions_unit::DefaultEvent;
use picker::PickerTarget;

/// FileInputType's view half for one dispatch over its element.
pub struct FileInputType<'a> {
    input_type: InputType<'a>,
}

impl<'a> FileInputType<'a> {
    pub fn new(element: HTMLInputElement<'a>) -> Self {
        Self {
            input_type: InputType::new(Type::kFile, element),
        }
    }
}

impl<'a> InputTypeView<'a> for FileInputType<'a> {
    fn GetElement(&self) -> &HTMLInputElement<'a> {
        self.input_type.GetElement()
    }
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleActivation(self.GetElement(), event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleActivation(self.GetElement(), event);
    }
    fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleActivation(self.GetElement(), event);
    }
    /// FileInputType::HandleDOMActivateEvent (file_input_type.cc:171-192).
    fn HandleDOMActivateEvent(&self, event: &DefaultEvent<'_>) {
        let input = self.GetElement();
        if let Some(picker) = input.Context().host.PickerEngine() {
            if picker.HandleDOMActivateEvent(input, PickerTarget::File(input)) {
                event.SetDefaultHandled();
            }
        }
    }
    fn OpenPopupView(&self) {
        let input = self.GetElement();
        if let Some(picker) = input.Context().host.PickerEngine() {
            picker.OpenPopupView(PickerTarget::File(input));
        }
    }
}

impl FileInputType<'_> {
    /// file_input_type.cc:97-100.
    pub fn ValueMissingWithState(required: bool, files_empty: bool) -> bool {
        required && files_empty
    }
}

impl picker::IFilePickerInput for HTMLInputElement<'_> {
    fn NodeId(&self) -> u64 {
        self.NodeId()
    }
    fn DocumentIdentity(&self) -> u128 {
        self.Context().DocumentIdentity()
    }
    fn DocumentURL(&self) -> String {
        self.DocumentURL()
    }
    fn FastHasAttribute(&self, name: &str) -> bool {
        self.FastHasAttribute(name)
    }
    fn Accept(&self) -> String {
        self.FastGetAttribute("accept")
    }
    fn Files(&self) -> Option<std::rc::Rc<picker::FileList>> {
        self.Files()
    }
    fn FileChooserOpened(&self, multiple: bool) -> picker::FileChooserProbe {
        self.Context()
            .host
            .FileChooserOpened(self.NodeId(), multiple)
    }
    fn OpenFileChooser(&self, request: picker::FileChooserRequest) {
        self.Context().host.OpenFileChooser(request);
    }
    fn DispatchCancelEvent(&self) {
        self.DispatchCancelEvent();
    }
}
