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
#![allow(non_snake_case)]

pub use fileapi::{File, FileList, NativeFileError, NativeFileReader};
use interaction_output::core::page::file_chooser::{FileChooserMode, FileChooserParams};
pub use interaction_output::core::page::file_chooser::{
    FileChooserProbe, FileChooserRequest, FileChooserResult, NativeFileInfo,
};
use std::{rc::Rc, sync::Arc};

// Kept: HTMLInputElement reads, probe::FileChooserOpened and ChromeClient::OpenFileChooser.
pub trait IFilePickerInput {
    fn NodeId(&self) -> u64;
    fn DocumentIdentity(&self) -> u128;
    fn DocumentURL(&self) -> String;
    fn FastHasAttribute(&self, name: &str) -> bool;
    fn Accept(&self) -> String;
    fn Files(&self) -> Option<Rc<FileList>>;
    fn FileChooserOpened(&self, multiple: bool) -> FileChooserProbe;
    fn OpenFileChooser(&self, request: FileChooserRequest);
    fn DispatchCancelEvent(&self);
}

// Kept: Blink FileInputType::ReceiveDroppedFiles's FileList / event dispatch (file_input_type.cc), impl in interaction (default_actions_unit/file_selection).
pub trait IFileSelection {
    fn Multiple(&self) -> bool;
    fn Directory(&self) -> bool;
    fn CurrentFiles(&self) -> Rc<FileList>;
    fn SetFiles(&self, files: Rc<FileList>);
    fn DispatchInput(&self);
    fn DispatchChange(&self);
    fn DispatchCancel(&self);
    fn EnumerateDroppedDirectory(&self, directory: Arc<File>) -> Result<(), &'static str>;
}

// Kept: FileInputType::OpenPopupView, FilesChosen and ReceiveDroppedFiles (file_input_type.cc).
pub trait IFilePickerEngine {
    fn OpenPopupView(&self, input: &dyn IFilePickerInput);
    fn FilesChosen(
        &self,
        input: &dyn IFileSelection,
        result: Option<FileChooserResult>,
        reader: Option<&Arc<dyn NativeFileReader>>,
        connected: bool,
    );
    fn DirectoryFilesChosen(
        &self,
        input: &dyn IFileSelection,
        result: Result<Vec<Arc<File>>, NativeFileError>,
    );
    fn ReceiveDroppedFiles(
        &self,
        input: &dyn IFileSelection,
        files: &[Arc<File>],
    ) -> Result<bool, &'static str>;
}

pub struct FilePickerEngine;

impl IFilePickerEngine for FilePickerEngine {
    /// FileInputType::OpenPopupView (file_input_type.cc:194-235) of `input`.
    fn OpenPopupView(&self, input: &dyn IFilePickerInput) {
        let multiple = input.FastHasAttribute("multiple");
        let probe = input.FileChooserOpened(multiple);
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
            accept_types: CollectAcceptTypes(&input.Accept()),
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
        input.OpenFileChooser(FileChooserRequest {
            document: input.DocumentIdentity(),
            input: input.NodeId(),
            params,
        });
    }
    /// FileInputType::FilesChosen (file_input_type.cc:480-505): the files of a
    /// FileChooser result (or HTMLInputElement::SetFilesFromPaths) replace the
    /// control's files. `connected_chooser` is HasConnectedFileChooser(): a
    /// chooser's result always dispatches input and change
    /// (FilePickerEventsFix, stable).
    fn FilesChosen(
        &self,
        operations: &dyn IFileSelection,
        result: Option<FileChooserResult>,
        reader: Option<&Arc<dyn NativeFileReader>>,
        connected_chooser: bool,
    ) {
        let (Some(mut result), Some(reader)) = (result, reader) else {
            operations.DispatchCancel();
            return;
        };
        // cc:482-492: files whose path is not a WTF String are dropped.
        result.files.retain(|file| !file.file_path.is_empty());
        let selected = CreateFileList(&result.files, &result.base_directory, reader);
        SetFilesAndDispatchEventsWithForce(operations, selected, connected_chooser);
    }

    fn DirectoryFilesChosen(
        &self,
        input: &dyn IFileSelection,
        result: Result<Vec<Arc<File>>, NativeFileError>,
    ) {
        match result {
            Ok(files) => {
                let selected = Rc::new(fileapi::FileList::default());
                for file in files {
                    selected.Append(file);
                }
                SetFilesAndDispatchEvents(input, selected);
            }
            Err(_) => input.DispatchCancel(),
        }
    }
    fn ReceiveDroppedFiles(
        &self,
        operations: &dyn IFileSelection,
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
}

/// CollectAcceptTypes (file_input_type.cc:62-71): the MIME types, then the
/// extensions.
fn CollectAcceptTypes(value: &str) -> Vec<String> {
    let mut accept_types = InputAcceptMIMETypes(value);
    accept_types.extend(InputAcceptFileExtensions(value));
    accept_types
}

/// FileInputType::CreateFileList (file_input_type.cc:298-371). Each native
/// file keeps the Page's lazy native reader as its backing (File::
/// CreateForUserProvidedFile / CreateWithRelativePath); no bytes are read
/// here.
fn CreateFileList(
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
                string_path,
                display_name,
                relative_path,
                content_type(&file.file_path),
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

/// Shared FileInputType::SetFilesAndDispatchEvents commit point for drops and
/// asynchronous native directory chooser completion.
fn SetFilesAndDispatchEvents(operations: &dyn IFileSelection, selected: Rc<FileList>) {
    SetFilesAndDispatchEventsWithForce(operations, selected, false);
}
/// FileInputType::SetFilesAndDispatchEvents (file_input_type.cc:462-478)
/// with its `force_change_event_` (set by FilesChosen while a FileChooser is
/// connected, cc:493-496).
fn SetFilesAndDispatchEventsWithForce(
    operations: &dyn IFileSelection,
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
// Source: html_input_element.cc:1736-1793. MIME token grammar is RFC2616;
// extensions deliberately accept every value beginning with a dot (length>=2).
fn IsRFC2616TokenCharacter(ch: u16) -> bool {
    ch <= 0x7f
        && ch > 0x20
        && !matches!(ch, 0x22 | 0x28 | 0x29 | 0x2c | 0x2f | 0x7b | 0x7d | 0x7f)
        && !(0x3a..=0x40).contains(&ch)
        && !(0x5b..=0x5d).contains(&ch)
}
fn ParseAcceptAttribute(value: &str, predicate: impl Fn(&[u16]) -> bool) -> Vec<String> {
    let mut types = Vec::new();
    for part in value.split(',') {
        let part = part.trim_matches(|ch| matches!(ch, '\t' | '\n' | '\u{000c}' | '\r' | ' '));
        if part.is_empty() || !predicate(&part.encode_utf16().collect::<Vec<_>>()) {
            continue;
        }
        types.push(
            foundation::String::FromUtf8(part.as_bytes())
                .DeprecatedLower(&icu_text::UnicodeProvider)
                .Utf8(),
        );
    }
    types
}
fn InputAcceptMIMETypes(value: &str) -> Vec<String> {
    ParseAcceptAttribute(value, |value| {
        let Some(slash) = value.iter().position(|ch| *ch == 0x2f) else {
            return false;
        };
        slash != 0
            && slash + 1 != value.len()
            && value
                .iter()
                .enumerate()
                .all(|(i, ch)| i == slash || IsRFC2616TokenCharacter(*ch))
    })
}
fn InputAcceptFileExtensions(value: &str) -> Vec<String> {
    ParseAcceptAttribute(value, |value| value.len() >= 2 && value[0] == 0x2e)
}
