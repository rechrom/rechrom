//! FileInputType (FileInputType : InputType, KeyboardClickableInputTypeView,
//! FileChooserClient): the view's DOMActivate and OpenPopupView, which open
//! the Page's file chooser (file_input_type.cc:171-235), the chooser's
//! completion (FilesChosen / FileChooserCanceled / CreateFileList,
//! cc:298-371,480-516) and ReceiveDroppedFiles / SetFilesAndDispatchEvents
//! (cc:436-479,527-568). The native File owner is passed through; no path,
//! bytes or FileList is reconstructed from script-visible strings.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/html/forms/file_input_type.cc.
use super::html_input_element::HTMLInputElement;
use super::input_type::{FormDataAppendAdmission, InputFormDataOperations, InputType, Type};
use super::input_type_view::InputTypeView;
use super::keyboard_clickable_input_type_view::KeyboardClickableInputTypeView;
use crate::default_actions_unit::DefaultEvent;
use interaction_event_dispatch::core::fileapi::form_data::FormData;
use interaction_event_dispatch::core::fileapi::{file::File, file_list::FileList};
use interaction_output::core::page::file_chooser::{
    FileChooserMode, FileChooserParams, FileChooserRequest, FileChooserResult, NativeFileInfo,
};
use std::{rc::Rc, sync::Arc};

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
    /// HTMLInputElement::HasActivationBehavior (html_input_element.cc:
    /// 1709-1711) is true for every type.
    fn HasActivationBehavior(&self) -> bool {
        true
    }
    fn HandleKeydownEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeydownEventFor(self.GetElement(), event);
    }
    fn HandleKeypressEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeypressEventFor(self.GetElement(), event);
    }
    fn HandleKeyupEvent(&self, event: &DefaultEvent<'_>) {
        KeyboardClickableInputTypeView::HandleKeyupEventFor(self.GetElement(), event);
    }
    /// FileInputType::HandleDOMActivateEvent (file_input_type.cc:171-192).
    fn HandleDOMActivateEvent(&self, event: &DefaultEvent<'_>) {
        let input = self.GetElement();
        if input.IsDisabledFormControl() {
            return;
        }
        let host = &input.Context().host;
        if !host.HasTransientUserActivation() {
            // Gap: Document::AddConsoleMessage of the kJavaScript kWarning
            // "File chooser dialog can only be shown with a user
            // activation." (cc:179-183); no console door reaches the
            // default actions.
            return;
        }
        // RuntimeEnabledFeatures::FileColorPickerConsumeActivationEnabled()
        // is stable (runtime_enabled_features.json5).
        host.ConsumeTransientUserActivation();
        self.OpenPopupView();
        event.SetDefaultHandled();
    }
    /// FileInputType::OpenPopupView (file_input_type.cc:194-235).
    fn OpenPopupView(&self) {
        OpenPopupView(self.GetElement());
    }
}

/// FileInputType::OpenPopupView (file_input_type.cc:194-235) of `input`.
pub fn OpenPopupView(input: &HTMLInputElement<'_>) {
    let host = &input.Context().host;
    let multiple = input.FastHasAttribute("multiple");
    let probe = host.FileChooserOpened(input.NodeId(), multiple);
    if probe.suppressed {
        if probe.canceled {
            // SetFilesAndDispatchEvents(nullptr): SetFiles(nullptr) is
            // false and no chooser forced a change (cc:462-478).
            input.DispatchCancelEvent();
        }
        return;
    }
    let is_directory = input.FastHasAttribute("webkitdirectory");
    let mode = if is_directory {
        FileChooserMode::kUploadFolder
    } else if multiple {
        FileChooserMode::kOpenMultiple
    } else {
        FileChooserMode::kOpen
    };
    let params = FileChooserParams {
        mode,
        title: String::new(),
        need_local_path: is_directory,
        accept_types: CollectAcceptTypes(input),
        selected_files: input
            .Files()
            .map(|files| files.PathsForUserVisibleFiles())
            .unwrap_or_default(),
        // RuntimeEnabledFeatures::MediaCaptureEnabled() is Android-only.
        use_media_capture: false,
        requestor: input.DocumentURL(),
        ..Default::default()
    };
    // Gap: UseCounter kInputTypeFile{Secure,Insecure}OriginOpenChooser
    // (cc:227-230) and input.PseudoStateChanged(kPseudoOpen) (cc:233; the
    // :open state of a file input is not tracked).
    host.OpenFileChooser(FileChooserRequest {
        document: input.Context().DocumentIdentity(),
        input: input.NodeId(),
        params,
    });
}

/// CollectAcceptTypes (file_input_type.cc:62-71): the MIME types, then the
/// extensions.
pub fn CollectAcceptTypes(input: &HTMLInputElement<'_>) -> Vec<String> {
    let mut accept_types = input.AcceptMIMETypes();
    accept_types.extend(input.AcceptFileExtensions());
    accept_types
}

/// FileInputType::CreateFileList (file_input_type.cc:298-371). Each native
/// file keeps the Page's lazy native reader as its backing (File::
/// CreateForUserProvidedFile / CreateWithRelativePath); no bytes are read
/// here.
pub fn CreateFileList(
    files: &[NativeFileInfo],
    base_dir: &str,
    reader: &Arc<dyn fileapi::NativeFileReader>,
) -> Rc<FileList> {
    let file_list = Rc::new(FileList::default());
    let content_type =
        |path: &str| fileapi::NativeFileReader::ContentType(&**reader, path).unwrap_or_default();
    // cc:304-352: a chosen directory exposes each file's path relative to
    // the parent of `base_dir`, with '/' separators.
    if !files.is_empty() && !base_dir.is_empty() {
        let root_path = fileapi::file_path::DirName(base_dir);
        let mut root_length = root_path.len();
        if !fileapi::file_path::EndsWithSeparator(&root_path) {
            root_length += 1;
        }
        if base_dir == root_path {
            root_length = 0;
        }
        for file in files {
            let string_path = file.file_path.clone();
            let display_name = if file.display_name.is_empty() {
                fileapi::file_path::BaseName(&string_path)
            } else {
                file.display_name.clone()
            };
            // base_subdirs is Android's content-URI form (cc:326-340).
            let relative_path = if !file.base_subdirs.is_empty() {
                let mut path = String::new();
                for subdir in &file.base_subdirs {
                    path.push_str(subdir);
                    path.push('/');
                }
                path.push_str(&display_name);
                path
            } else {
                string_path
                    .get(root_length..)
                    .unwrap_or(&string_path)
                    .replace('\\', "/")
            };
            file_list.Append(File::CreateForNativePath(
                string_path.clone(),
                display_name,
                relative_path,
                content_type(&string_path),
                None,
                reader.clone(),
            ));
        }
        return file_list;
    }
    // cc:354-369 (the native_file arm; no filesystem: files are chosen).
    for file in files {
        let name = if file.display_name.is_empty() {
            fileapi::file_path::BaseName(&file.file_path)
        } else {
            file.display_name.clone()
        };
        file_list.Append(File::CreateForNativePath(
            file.file_path.clone(),
            name,
            String::new(),
            content_type(&file.file_path),
            None,
            reader.clone(),
        ));
    }
    file_list
}

/// FileInputType::FilesChosen (file_input_type.cc:480-505): the files of a
/// FileChooser result (or HTMLInputElement::SetFilesFromPaths) replace the
/// control's files. `connected_chooser` is HasConnectedFileChooser(): a
/// chooser's result always dispatches input and change
/// (FilePickerEventsFix, stable).
pub fn FilesChosen(
    operations: &dyn FileInputDropOperations,
    mut result: FileChooserResult,
    reader: &Arc<dyn fileapi::NativeFileReader>,
    connected_chooser: bool,
) {
    // cc:482-492: files whose path is not a WTF String are dropped.
    result.files.retain(|file| !file.file_path.is_empty());
    let selected = CreateFileList(&result.files, &result.base_directory, reader);
    SetFilesAndDispatchEventsWithForce(operations, selected, connected_chooser);
}

/// FileInputType::FileChooserCanceled (file_input_type.cc:507-516).
pub fn FileChooserCanceled(operations: &dyn FileInputDropOperations) {
    operations.DispatchCancel();
}

impl FileInputType<'_> {
    /// file_input_type.cc:97-100.
    pub fn ValueMissingWithState(required: bool, files_empty: bool) -> bool {
        required && files_empty
    }

    /// FileInputType::AppendToFormData, cc:147-158. Preserve canonical File
    /// backing identity; an empty chooser contributes the source empty File.
    pub fn AppendWithOperations(
        element: &dyn InputFormDataOperations,
        data: &mut FormData,
    ) -> Result<(), FormDataAppendAdmission> {
        let files = element
            .FilesForFormData()
            .ok_or(FormDataAppendAdmission::FileList)?;
        let name = element.NameForFormData();
        if files.length() == 0 {
            data.AppendFileFromElement(
                &name,
                File::Create(
                    String::new(),
                    "application/octet-stream".into(),
                    File::NowMilliseconds(),
                    Arc::from([]),
                ),
            );
        } else {
            for index in 0..files.length() {
                data.AppendFileFromElement(
                    &name,
                    files.item(index).expect("canonical FileList entry"),
                );
            }
        }
        Ok(())
    }
}
// Kept: Blink FileInputType::ReceiveDroppedFiles's FileList / event dispatch (file_input_type.cc), impl in interaction (file_input_drop).
pub trait FileInputDropOperations {
    fn Multiple(&self) -> bool;
    fn Directory(&self) -> bool;
    fn CurrentFiles(&self) -> Rc<FileList>;
    fn SetFiles(&self, files: Rc<FileList>);
    fn DispatchInput(&self);
    fn DispatchChange(&self);
    fn DispatchCancel(&self);
    fn EnumerateDroppedDirectory(&self, directory: Arc<File>) -> Result<(), &'static str>;
}
pub fn ReceiveDroppedFiles(
    operations: &dyn FileInputDropOperations,
    files: &[Arc<File>],
) -> Result<bool, &'static str> {
    let mut paths = files.iter().filter(|file| !file.GetPath().is_empty());
    let Some(first) = paths.next() else {
        return Ok(false);
    };
    if operations.Directory() {
        operations.EnumerateDroppedDirectory(first.clone())?;
        return Ok(true);
    }
    let selected = Rc::new(FileList::default());
    selected.Append(first.clone());
    if operations.Multiple() {
        for file in paths {
            selected.Append(file.clone());
        }
    }
    SetFilesAndDispatchEvents(operations, selected);
    Ok(true)
}
/// Shared FileInputType::SetFilesAndDispatchEvents commit point for drops and
/// asynchronous native directory chooser completion.
pub fn SetFilesAndDispatchEvents(operations: &dyn FileInputDropOperations, selected: Rc<FileList>) {
    SetFilesAndDispatchEventsWithForce(operations, selected, false);
}
/// FileInputType::SetFilesAndDispatchEvents (file_input_type.cc:462-478)
/// with its `force_change_event_` (set by FilesChosen while a FileChooser is
/// connected, cc:493-496).
pub fn SetFilesAndDispatchEventsWithForce(
    operations: &dyn FileInputDropOperations,
    selected: Rc<FileList>,
    force: bool,
) {
    let old = operations.CurrentFiles();
    let changed = old.length() != selected.length()
        || (0..old.length()).any(|index| {
            !old.item(index)
                .zip(selected.item(index))
                .is_some_and(|(a, b)| a.HasSameSource(&b))
        });
    operations.SetFiles(selected);
    if changed || force {
        operations.DispatchInput();
        operations.DispatchChange();
    } else {
        operations.DispatchCancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use interaction_event_dispatch::core::fileapi::{file_list::FileList, form_data::EntryValue};
    use std::rc::Rc;
    struct Input(Rc<FileList>);
    impl InputFormDataOperations for Input {
        fn NameForFormData(&self) -> Rc<[u16]> {
            Rc::from([117, 112, 108, 111, 97, 100])
        }
        fn ValueForFormData(&self) -> Rc<[u16]> {
            panic!("file entry never reads the input string value")
        }
        fn FilesForFormData(&self) -> Option<Rc<FileList>> {
            Some(self.0.clone())
        }
    }
    #[test]
    fn file_entries_preserve_backing_and_empty_selection_is_an_empty_file() {
        let input = Input(Rc::new(FileList::default()));
        let mut empty = FormData::default();
        FileInputType::AppendWithOperations(&input, &mut empty).unwrap();
        let EntryValue::File(file) = empty.Get("upload").unwrap() else {
            panic!("expected File");
        };
        assert_eq!(file.name(), "");
        assert_eq!(file.type_(), "application/octet-stream");
        assert_eq!(file.TrySize().unwrap(), 0);
        let selected = File::Create(
            "report.bin".into(),
            "application/octet-stream".into(),
            1,
            Arc::from([1, 2, 3]),
        );
        input.0.Append(selected.clone());
        let mut data = FormData::default();
        FileInputType::AppendWithOperations(&input, &mut data).unwrap();
        let EntryValue::File(file) = data.Get("upload").unwrap() else {
            panic!("expected File");
        };
        assert!(Arc::ptr_eq(&selected, &file));
    }
}

/// FileInputType.cc:122-145. Only File's canonical native source triples are
/// persisted. Blob-created files are skipped by File::AppendToControlState.
pub fn SaveFormControlState(files: &FileList, drop_referenced_paths: bool) -> Vec<Rc<[u16]>> {
    if drop_referenced_paths {
        return Vec::new();
    }
    let mut state = Vec::new();
    for index in 0..files.length() {
        files
            .item(index)
            .expect("live file list")
            .AppendToControlState(&mut state);
    }
    state
        .into_iter()
        .map(|value| value.encode_utf16().collect::<Vec<_>>().into())
        .collect()
}
/// Restored native files keep lazy host-backed content. No bytes or metadata
/// are manufactured from a serialized path.
pub fn RestoreFormControlState(
    state: &[Rc<[u16]>],
    reader: Arc<dyn interaction_event_dispatch::core::fileapi::native_file::NativeFileReader>,
) -> Result<Option<Rc<FileList>>, navigation_history::FormStateRestoreError> {
    if state.len() % 3 != 0 {
        return Ok(None);
    }
    let files = Rc::new(FileList::default());
    let mut index = 0;
    while index < state.len() {
        if let Some(file) = File::CreateFromControlState(state, &mut index, reader.clone())
            .map_err(|error| {
                navigation_history::FormStateRestoreError::NativeFileUnavailable(format!(
                    "{error:?}"
                ))
            })?
        {
            files.Append(file);
        }
    }
    Ok(Some(files))
}

/// FileInputType::FilesFromFormControlState, cc:116-120.
pub fn FilesFromFormControlState(state: &[Rc<[u16]>]) -> Vec<Rc<[u16]>> {
    let mut paths = Vec::new();
    let mut index = 0;
    while index < state.len() {
        paths.push(File::PathFromControlStateUTF16(state, &mut index));
    }
    paths
}
