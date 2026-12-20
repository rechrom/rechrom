//! The browser side of a file input's FileChooser: content's FileChooserImpl
//! → WebContentsDelegate::RunFileChooser → FileSelectHelper, which shows the
//! platform's select-file dialog (ui/shell_dialogs) off the document
//! sequence, enumerates an upload folder, and replies to the Page with the
//! chosen files (or none when the dialog was dismissed). DevTools'
//! DOM.setFileInputFiles enters here too for a webkitdirectory input
//! (FileChooser::EnumerateChosenDirectory).
//!
//! Platform branches follow ui/shell_dialogs: Windows shows IFileOpenDialog
//! (select_file_dialog_win.cc → execute_select_file_win.cc). Gap: macOS
//! (select_file_dialog_mac.mm, NSOpenPanel) and Linux
//! (select_file_dialog_linux_portal.cc / GTK) are not translated yet and
//! cancel the chooser. A displayless host has no dialog either and cancels,
//! as headless Chrome does when DevTools does not intercept the chooser.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! chrome/browser/file_select_helper.cc (RunFileChooser, GetFileTypesFromAcceptType,
//! StartNewEnumeration), ui/shell_dialogs/execute_select_file_win.cc
//! (ExecuteSelectSingleFile, ExecuteSelectMultipleFile, ExecuteSelectFolder),
//! content/browser/web_contents/file_chooser_impl.cc.
use std::sync::mpsc;

use browser::page::{FileChooserCompletion, RunFileChooserRequest};
use interaction::embedder::file_chooser::{FileChooserMode, FileChooserResult, NativeFileInfo};

/// FileSelectHelper::RunFileChooser for `request`: the dialog runs on its own
/// thread (FileSelectHelper's dialog task runner); the reply is posted to the
/// Page's document sequence as `Command::FileChooserCompleted`.
pub(crate) fn run(
    request: RunFileChooserRequest,
    native_window: bool,
    reply: mpsc::Sender<crate::page_runtime::Command>,
) {
    let request_id = request.request_id;
    let spawned = std::thread::Builder::new()
        .name("file-chooser".into())
        .spawn({
            let reply = reply.clone();
            move || {
                let result = if native_window {
                    show_dialog(&request)
                } else {
                    None
                };
                let _ = reply.send(crate::page_runtime::Command::FileChooserCompleted(
                    FileChooserCompletion { request_id, result },
                ));
            }
        });
    if spawned.is_err() {
        let _ = reply.send(crate::page_runtime::Command::FileChooserCompleted(
            FileChooserCompletion {
                request_id,
                result: None,
            },
        ));
    }
}

/// FileChooser::EnumerateChosenDirectory for DOM.setFileInputFiles on a
/// webkitdirectory input (file_input_type.cc:522-530): the files under
/// `directory`, enumerated off the document sequence, return as
/// `Command::FileInputDirectoryFiles`.
pub(crate) fn enumerate_for_input(
    frame: Option<u64>,
    input: u64,
    directory: String,
    reply: mpsc::Sender<crate::page_runtime::Command>,
) {
    let send = move |result| {
        let _ = reply.send(crate::page_runtime::Command::FileInputDirectoryFiles {
            frame,
            input,
            result,
        });
    };
    let worker = send.clone();
    if std::thread::Builder::new()
        .name("file-chooser-enumeration".into())
        .spawn(move || worker(enumerate_folder(&directory)))
        .is_err()
    {
        send(None);
    }
}

/// FileSelectHelper::StartNewEnumeration (file_select_helper.cc): the files
/// (not directories) below `folder`, recursively, with the chosen folder as
/// the result's base directory. None when the folder cannot be read.
pub(crate) fn enumerate_folder(folder: &str) -> Option<FileChooserResult> {
    let root = std::path::Path::new(folder);
    if !root.is_dir() {
        return None;
    }
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                pending.push(path);
            } else if let Some(file_path) = path.to_str() {
                files.push(NativeFileInfo {
                    file_path: file_path.to_owned(),
                    ..Default::default()
                });
            }
        }
    }
    Some(FileChooserResult {
        files,
        base_directory: folder.to_owned(),
    })
}

/// The chosen paths of the platform dialog, mapped into the mojom result
/// (FileSelectHelper::MultiFilesSelected / FileSelected, and the folder
/// enumeration for kUploadFolder). None when dismissed.
fn show_dialog(request: &RunFileChooserRequest) -> Option<FileChooserResult> {
    let paths = platform::select_files(request)?;
    if request.params.mode == FileChooserMode::kUploadFolder {
        return enumerate_folder(paths.first()?);
    }
    Some(FileChooserResult {
        files: paths
            .into_iter()
            .map(|file_path| NativeFileInfo {
                file_path,
                ..Default::default()
            })
            .collect(),
        base_directory: String::new(),
    })
}

/// One filter of the dialog: its description and the "*.ext" patterns.
#[cfg_attr(not(windows), allow(dead_code))]
struct FileTypeFilter {
    description: String,
    extensions: Vec<String>,
}

/// FileSelectHelper::GetFileTypesFromAcceptType (file_select_helper.cc):
/// the accept types' extensions (".ext" taken as is, a MIME type through
/// net::GetExtensionsForMimeType, `type/*` through its well-known family)
/// in one filter; an "All Files" choice is always added by the dialog
/// (include_all_files).
#[cfg_attr(not(windows), allow(dead_code))]
fn file_types_from_accept_types(accept_types: &[String]) -> Option<FileTypeFilter> {
    let mut extensions: Vec<String> = Vec::new();
    let mut valid_mime_types = 0;
    let mut description = None;
    for accept_type in accept_types {
        if let Some(extension) = accept_type.strip_prefix('.') {
            push_unique(&mut extensions, extension);
            continue;
        }
        let mime_extensions = extensions_for_mime_type(accept_type);
        if mime_extensions.is_empty() {
            continue;
        }
        valid_mime_types += 1;
        description = match accept_type.as_str() {
            "image/*" => Some("Image Files"),
            "audio/*" => Some("Audio Files"),
            "video/*" => Some("Video Files"),
            _ => None,
        };
        for extension in mime_extensions {
            push_unique(&mut extensions, extension);
        }
    }
    if extensions.is_empty() {
        return None;
    }
    // A single wildcard family keeps its own name (IDS_IMAGE_FILES, ...);
    // anything else is "Custom Files" (IDS_CUSTOM_FILES).
    let description = if valid_mime_types == 1 && accept_types.len() == 1 {
        description.unwrap_or("Custom Files")
    } else {
        "Custom Files"
    };
    Some(FileTypeFilter {
        description: description.to_owned(),
        extensions,
    })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn push_unique(extensions: &mut Vec<String>, extension: &str) {
    let extension = extension.to_ascii_lowercase();
    if !extension.is_empty() && !extensions.contains(&extension) {
        extensions.push(extension);
    }
}

/// net::GetExtensionsForMimeType (net/base/mime_util.cc) over the primary
/// mappings of the platform-independent table, including the `image/*`,
/// `audio/*`, `video/*` and `text/*` families.
#[cfg_attr(not(windows), allow(dead_code))]
fn extensions_for_mime_type(mime_type: &str) -> Vec<&'static str> {
    const TABLE: &[(&str, &[&str])] = &[
        ("image/png", &["png"]),
        ("image/jpeg", &["jpg", "jpeg", "jpe", "jfif", "pjpeg", "pjp"]),
        ("image/gif", &["gif"]),
        ("image/webp", &["webp"]),
        ("image/avif", &["avif"]),
        ("image/bmp", &["bmp"]),
        ("image/svg+xml", &["svg", "svgz"]),
        ("image/x-icon", &["ico"]),
        ("image/tiff", &["tiff", "tif"]),
        ("image/apng", &["apng"]),
        ("audio/mpeg", &["mp3"]),
        ("audio/wav", &["wav"]),
        ("audio/ogg", &["ogg", "oga", "opus"]),
        ("audio/flac", &["flac"]),
        ("audio/mp4", &["m4a"]),
        ("audio/webm", &["weba"]),
        ("video/mp4", &["mp4", "m4v"]),
        ("video/webm", &["webm"]),
        ("video/ogg", &["ogv", "ogm"]),
        ("video/quicktime", &["mov"]),
        ("text/plain", &["txt", "text"]),
        ("text/html", &["html", "htm", "shtml", "shtm"]),
        ("text/css", &["css"]),
        ("text/csv", &["csv"]),
        ("text/javascript", &["js", "mjs"]),
        ("text/xml", &["xml"]),
        ("application/pdf", &["pdf"]),
        ("application/json", &["json"]),
        ("application/zip", &["zip"]),
        ("application/xml", &["xml"]),
        ("application/msword", &["doc"]),
        (
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            &["docx"],
        ),
        ("application/vnd.ms-excel", &["xls"]),
        (
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            &["xlsx"],
        ),
    ];
    let mime_type = mime_type.to_ascii_lowercase();
    if let Some(family) = mime_type.strip_suffix("/*") {
        return TABLE
            .iter()
            .filter(|(mime, _)| mime.split('/').next() == Some(family))
            .flat_map(|(_, extensions)| extensions.iter().copied())
            .collect();
    }
    TABLE
        .iter()
        .filter(|(mime, _)| *mime == mime_type)
        .flat_map(|(_, extensions)| extensions.iter().copied())
        .collect()
}

#[cfg(windows)]
mod platform {
    //! ui/shell_dialogs/execute_select_file_win.cc: IFileOpenDialog on a
    //! COM single-threaded apartment of the dialog thread.
    use super::{file_types_from_accept_types, RunFileChooserRequest};
    use interaction::embedder::file_chooser::FileChooserMode;
    use std::ffi::c_void;
    use std::ptr;

    type HRESULT = i32;

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    /// CLSID_FileOpenDialog {DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7}.
    const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xDC1C_5A9C,
        data2: 0xE88A,
        data3: 0x4DDE,
        data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
    };
    /// IID_IFileOpenDialog {D57C7288-D4AD-4768-BE02-9D969532D960}.
    const IID_IFILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xD57C_7288,
        data2: 0xD4AD,
        data3: 0x4768,
        data4: [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60],
    };
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const FOS_NOCHANGEDIR: u32 = 0x8;
    const FOS_PICKFOLDERS: u32 = 0x20;
    const FOS_FORCEFILESYSTEM: u32 = 0x40;
    const FOS_ALLOWMULTISELECT: u32 = 0x200;
    const FOS_PATHMUSTEXIST: u32 = 0x800;
    const FOS_FILEMUSTEXIST: u32 = 0x1000;
    const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

    #[repr(C)]
    struct FilterSpec {
        name: *const u16,
        spec: *const u16,
    }

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }
    type Unused = *const c_void;
    /// IFileOpenDialog : IFileDialog : IModalWindow : IUnknown
    /// (shobjidl_core.h), every slot in declaration order.
    #[repr(C)]
    struct IFileOpenDialogVtbl {
        unknown: IUnknownVtbl,
        show: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
        set_file_types: unsafe extern "system" fn(*mut c_void, u32, *const FilterSpec) -> HRESULT,
        set_file_type_index: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        _get_file_type_index: Unused,
        _advise: Unused,
        _unadvise: Unused,
        set_options: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        get_options: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        _set_default_folder: Unused,
        _set_folder: Unused,
        _get_folder: Unused,
        _get_current_selection: Unused,
        _set_file_name: Unused,
        _get_file_name: Unused,
        set_title: unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT,
        _set_ok_button_label: Unused,
        _set_file_name_label: Unused,
        _get_result: Unused,
        _add_place: Unused,
        _set_default_extension: Unused,
        _close: Unused,
        _set_client_guid: Unused,
        _clear_client_data: Unused,
        _set_filter: Unused,
        get_results: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
        _get_selected_items: Unused,
    }
    /// IShellItemArray (shobjidl_core.h).
    #[repr(C)]
    struct IShellItemArrayVtbl {
        unknown: IUnknownVtbl,
        _bind_to_handler: Unused,
        _get_property_store: Unused,
        _get_property_description_list: Unused,
        _get_attributes: Unused,
        get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
        get_item_at: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT,
        _enum_items: Unused,
    }
    /// IShellItem (shobjidl_core.h).
    #[repr(C)]
    struct IShellItemVtbl {
        unknown: IUnknownVtbl,
        _bind_to_handler: Unused,
        _get_parent: Unused,
        get_display_name: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> HRESULT,
        _get_attributes: Unused,
        _compare: Unused,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> HRESULT;
        fn CoUninitialize();
        fn CoCreateInstance(
            clsid: *const Guid,
            outer: *mut c_void,
            context: u32,
            iid: *const Guid,
            object: *mut *mut c_void,
        ) -> HRESULT;
        fn CoTaskMemFree(memory: *mut c_void);
    }

    /// One COM reference, released on drop.
    struct ComPtr<V>(*mut c_void, std::marker::PhantomData<V>);
    impl<V> ComPtr<V> {
        unsafe fn vtbl(&self) -> &V {
            &**(self.0 as *mut *const V)
        }
    }
    impl<V> Drop for ComPtr<V> {
        fn drop(&mut self) {
            unsafe {
                let unknown = &**(self.0 as *mut *const IUnknownVtbl);
                (unknown.release)(self.0);
            }
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// ExecuteSelectFile (execute_select_file_win.cc) for the chooser's mode:
    /// the chosen file-system paths, None when cancelled or failed.
    pub(super) fn select_files(request: &RunFileChooserRequest) -> Option<Vec<String>> {
        let initialized = unsafe {
            CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
        };
        let result = unsafe { select_files_in_apartment(request) };
        if initialized >= 0 {
            unsafe { CoUninitialize() };
        }
        result
    }

    unsafe fn select_files_in_apartment(request: &RunFileChooserRequest) -> Option<Vec<String>> {
        let mut object = ptr::null_mut();
        let created = CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_OPEN_DIALOG,
            &mut object,
        );
        if created < 0 || object.is_null() {
            return None;
        }
        let dialog = ComPtr::<IFileOpenDialogVtbl>(object, std::marker::PhantomData);
        let vtbl = dialog.vtbl();
        let mut options = 0;
        if (vtbl.get_options)(dialog.0, &mut options) < 0 {
            return None;
        }
        options |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST;
        let folder = matches!(
            request.params.mode,
            FileChooserMode::kUploadFolder | FileChooserMode::kOpenDirectory
        );
        if folder {
            // ExecuteSelectFolder.
            options |= FOS_PICKFOLDERS;
        } else {
            options |= FOS_FILEMUSTEXIST;
            if request.params.mode == FileChooserMode::kOpenMultiple {
                // ExecuteSelectMultipleFile.
                options |= FOS_ALLOWMULTISELECT;
            }
        }
        if (vtbl.set_options)(dialog.0, options) < 0 {
            return None;
        }
        // IDS_SELECT_UPLOAD_FOLDER_DIALOG_TITLE for an upload folder; the
        // params' title (empty for a file input) otherwise.
        let title = if request.params.mode == FileChooserMode::kUploadFolder {
            "Select Folder to Upload".to_owned()
        } else {
            request.params.title.clone()
        };
        let title = (!title.is_empty()).then(|| wide(&title));
        if let Some(title) = &title {
            (vtbl.set_title)(dialog.0, title.as_ptr());
        }
        // The accept filter, then "All Files" (include_all_files).
        let filter = (!folder)
            .then(|| file_types_from_accept_types(&request.params.accept_types))
            .flatten();
        let mut strings = Vec::new();
        if let Some(filter) = &filter {
            let spec = filter
                .extensions
                .iter()
                .map(|extension| format!("*.{extension}"))
                .collect::<Vec<_>>()
                .join(";");
            strings.push((wide(&filter.description), wide(&spec)));
        }
        if !folder {
            strings.push((wide("All Files"), wide("*.*")));
            let specs: Vec<FilterSpec> = strings
                .iter()
                .map(|(name, spec)| FilterSpec {
                    name: name.as_ptr(),
                    spec: spec.as_ptr(),
                })
                .collect();
            if (vtbl.set_file_types)(dialog.0, specs.len() as u32, specs.as_ptr()) >= 0 {
                (vtbl.set_file_type_index)(dialog.0, 1);
            }
        }
        // Gap: the dialog has no owner window (ExecuteSelectFile passes the
        // browser window's HWND), so it is not modal to the browser window.
        if (vtbl.show)(dialog.0, ptr::null_mut()) < 0 {
            // HRESULT_FROM_WIN32(ERROR_CANCELLED) or a failure: no files.
            return None;
        }
        let mut results = ptr::null_mut();
        if (vtbl.get_results)(dialog.0, &mut results) < 0 || results.is_null() {
            return None;
        }
        let results = ComPtr::<IShellItemArrayVtbl>(results, std::marker::PhantomData);
        let items = results.vtbl();
        let mut count = 0;
        if (items.get_count)(results.0, &mut count) < 0 {
            return None;
        }
        let mut paths = Vec::new();
        for index in 0..count {
            let mut item = ptr::null_mut();
            if (items.get_item_at)(results.0, index, &mut item) < 0 || item.is_null() {
                continue;
            }
            let item = ComPtr::<IShellItemVtbl>(item, std::marker::PhantomData);
            let mut name = ptr::null_mut();
            if (item.vtbl().get_display_name)(item.0, SIGDN_FILESYSPATH, &mut name) < 0
                || name.is_null()
            {
                continue;
            }
            let mut length = 0;
            while *name.add(length) != 0 {
                length += 1;
            }
            let path = String::from_utf16(std::slice::from_raw_parts(name, length)).ok();
            CoTaskMemFree(name.cast());
            if let Some(path) = path {
                paths.push(path);
            }
        }
        (!paths.is_empty()).then_some(paths)
    }
}

#[cfg(not(windows))]
mod platform {
    //! Gap: ui/shell_dialogs' NSOpenPanel (select_file_dialog_mac.mm) and
    //! the Linux portal / GTK dialogs are not translated; the chooser is
    //! cancelled.
    use super::RunFileChooserRequest;
    pub(super) fn select_files(_request: &RunFileChooserRequest) -> Option<Vec<String>> {
        None
    }
}
