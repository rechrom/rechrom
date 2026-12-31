//! File and color input activation and picker dispatch.
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
//! third_party/blink/renderer/core/html/forms/{file_input_type.cc:171-235,
//! color_input_type.cc:248-290,html_input_element.cc:2661-2663}.

#![allow(non_snake_case)]

pub use color_picker::*;
pub use file_picker::*;
use std::sync::Arc;

/// Each reply borrows the live input only for this turn. Native results
/// move to the selected child without copying a file list or its backing.
pub enum PickerReply<'a> {
    Files {
        input: &'a dyn IFileSelection,
        result: Option<FileChooserResult>,
        reader: Option<&'a Arc<dyn NativeFileReader>>,
        connected: bool,
    },
    Directory {
        input: &'a dyn IFileSelection,
        files: Result<Vec<Arc<File>>, NativeFileError>,
    },
    Color {
        input: &'a dyn IColorPickerInput,
        reply: ColorChooserReply,
    },
}

pub enum PickerTarget<'a> {
    File(&'a dyn IFilePickerInput),
    Color(&'a dyn IColorPickerInput),
}

// Kept: HTMLInputElement and LocalFrame activation checks in both HandleDOMActivateEvent paths.
pub trait IPickerActivation {
    fn IsDisabledFormControl(&self) -> bool;
    fn HasTransientUserActivation(&self) -> bool;
    fn ConsumeTransientUserActivation(&self);
}

// Kept: FileInputType and ColorInputType share activation and route to distinct chooser clients.
pub trait IPickerEngine {
    fn HandleDOMActivateEvent(
        &self,
        activation: &dyn IPickerActivation,
        target: PickerTarget<'_>,
    ) -> bool;
    fn OpenPopupView(&self, target: PickerTarget<'_>);
    fn Complete(&self, reply: PickerReply<'_>);
    fn ReceiveDroppedFiles(
        &self,
        input: &dyn IFileSelection,
        files: &[Arc<File>],
    ) -> Result<bool, &'static str>;
}

pub struct PickerEngine {
    file: Box<dyn IFilePickerEngine>,
    color: Box<dyn IColorPickerEngine>,
}

impl PickerEngine {
    pub fn new(file: Box<dyn IFilePickerEngine>, color: Box<dyn IColorPickerEngine>) -> Self {
        Self { file, color }
    }
}

impl Default for PickerEngine {
    fn default() -> Self {
        Self::new(Box::new(FilePickerEngine), Box::new(ColorPickerEngine))
    }
}

impl IPickerEngine for PickerEngine {
    fn HandleDOMActivateEvent(
        &self,
        activation: &dyn IPickerActivation,
        target: PickerTarget<'_>,
    ) -> bool {
        if activation.IsDisabledFormControl() || !activation.HasTransientUserActivation() {
            // Gap: the console warning for missing activation.
            return false;
        }
        // FileColorPickerConsumeActivation is stable. showPicker() consumes
        // in HTMLInputElement after binding checks and enters OpenPopupView directly.
        activation.ConsumeTransientUserActivation();
        self.OpenPopupView(target);
        true
    }

    fn OpenPopupView(&self, target: PickerTarget<'_>) {
        match target {
            PickerTarget::File(input) => self.file.OpenPopupView(input),
            PickerTarget::Color(input) => self.color.OpenPopupView(input),
        }
    }

    fn Complete(&self, reply: PickerReply<'_>) {
        match reply {
            PickerReply::Files {
                input,
                result,
                reader,
                connected,
            } => self.file.FilesChosen(input, result, reader, connected),
            PickerReply::Directory { input, files } => self.file.DirectoryFilesChosen(input, files),
            PickerReply::Color { input, reply } => self.color.Reply(input, reply),
        }
    }

    fn ReceiveDroppedFiles(
        &self,
        input: &dyn IFileSelection,
        files: &[Arc<File>],
    ) -> Result<bool, &'static str> {
        self.file.ReceiveDroppedFiles(input, files)
    }
}
