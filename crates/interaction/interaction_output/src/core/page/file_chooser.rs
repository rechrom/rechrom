//! The file chooser request and result values ChromeClient::OpenFileChooser
//! carries between a file input's FileInputType and the embedder's file
//! dialog (the mojom FileChooser interface: blink.mojom.FileChooserParams,
//! NativeFileInfo, FileChooserResult), and the DevTools probe's answer
//! (probe::FileChooserOpened).
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/public/mojom/choosers/file_chooser.mojom:14-127,
//! third_party/blink/renderer/core/html/forms/file_input_type.cc:194-235,
//! third_party/blink/renderer/core/inspector/inspector_page_agent.cc:
//! 1902-1916.

/// FileChooserParams.Mode (file_chooser.mojom:15-36).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileChooserMode {
    /// One existing file.
    #[default]
    kOpen,
    /// Like kOpen, several files.
    kOpenMultiple,
    /// A folder for upload: the result lists its descendant files
    /// (`<input type=file webkitdirectory>`).
    kUploadFolder,
    /// One existing directory.
    kOpenDirectory,
    /// A possibly nonexistent file to save.
    kSave,
}

/// blink.mojom.FileChooserParams (file_chooser.mojom:14-80). Paths are the
/// platform paths as WTF strings (FilePathToString); `requestor` is the
/// Document URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChooserParams {
    pub mode: FileChooserMode,
    /// The dialog title; empty for the default "Open" / "Save".
    pub title: String,
    /// The default name for kSave.
    pub default_file_name: String,
    /// FileList::PathsForUserVisibleFiles of the control's current files.
    pub selected_files: Vec<String>,
    /// The lower-cased MIME types and ".ext" extensions of the `accept`
    /// attribute (HTMLInputElement::AcceptMIMETypes, then
    /// AcceptFileExtensions; file_input_type.cc:62-71).
    pub accept_types: Vec<String>,
    pub need_local_path: bool,
    pub use_media_capture: bool,
    pub open_writable: bool,
    pub requestor: String,
}

impl Default for FileChooserParams {
    /// The mojom defaults (file_chooser.mojom:37,64,68,74).
    fn default() -> Self {
        Self {
            mode: FileChooserMode::kOpen,
            title: String::new(),
            default_file_name: String::new(),
            selected_files: Vec::new(),
            accept_types: Vec::new(),
            need_local_path: true,
            use_media_capture: false,
            open_writable: false,
            requestor: String::new(),
        }
    }
}

/// FileInputType::NewFileChooser(params) as ChromeClient::OpenFileChooser
/// receives it: the FileChooserClient (the file input `input` of the
/// Document `document`) and its params.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChooserRequest {
    /// The DOM owner identity of the input's Document.
    pub document: u128,
    /// The file input's node id.
    pub input: u64,
    pub params: FileChooserParams,
}

/// blink.mojom.NativeFileInfo (file_chooser.mojom:82-101). The
/// FileSystemFileInfo arm of FileChooserFileInfo is not carried: no Rechrom
/// chooser returns filesystem: URLs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NativeFileInfo {
    /// The full platform path.
    pub file_path: String,
    /// File.name; the base name of `file_path` when empty.
    pub display_name: String,
    /// Display names of the ancestors below `base_directory` (Android only).
    pub base_subdirs: Vec<String>,
}

/// blink.mojom.FileChooserResult (file_chooser.mojom:117-127). A cancelled
/// or refused chooser has no result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileChooserResult {
    pub files: Vec<NativeFileInfo>,
    /// The chosen folder for kUploadFolder (and the enumerated directory of
    /// EnumerateChosenDirectory); empty otherwise.
    pub base_directory: String,
}

/// probe::FileChooserOpened's out-parameters (InspectorPageAgent::
/// FileChooserOpened, inspector_page_agent.cc:1902-1916): DevTools
/// intercepts the dialog (`suppressed`) and may cancel it at once
/// (`canceled`, Page.setInterceptFileChooserDialog's `cancel`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileChooserProbe {
    pub suppressed: bool,
    pub canceled: bool,
}
