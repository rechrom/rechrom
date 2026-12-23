//! FileSelectHelper's desktop file selection and directory enumeration.
use interaction::embedder::file_chooser::FileChooserParams;
use interaction::embedder::file_chooser::{FileChooserMode, FileChooserResult, NativeFileInfo};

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
pub(crate) fn show_dialog(request: &FileChooserParams) -> Option<FileChooserResult> {
    let paths = platform::select_files(request)?;
    if request.mode == FileChooserMode::kUploadFolder {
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

#[cfg(windows)]
use platform_windows::file_chooser as platform;

#[cfg(not(windows))]
mod platform {
    //! Gap: ui/shell_dialogs' NSOpenPanel (select_file_dialog_mac.mm) and
    //! the Linux portal / GTK dialogs are not translated; the chooser is
    //! cancelled.
    use super::FileChooserParams;
    pub(super) fn select_files(_request: &FileChooserParams) -> Option<Vec<String>> {
        None
    }
}
