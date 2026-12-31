//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! core/html/forms/form_controller.{h,cc}.
use fileapi::{File, FileList};
use std::{rc::Rc, sync::Arc};

/// FileInputType.cc:122-145. Only File's canonical native source triples are
/// persisted. Blob-created files are skipped by File::AppendToControlState.
pub(super) fn SaveFormControlState(
    files: &FileList,
    drop_referenced_paths: bool,
) -> Vec<Rc<[u16]>> {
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
pub(super) fn RestoreFormControlState(
    state: &[Rc<[u16]>],
    reader: Arc<dyn fileapi::NativeFileReader>,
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
pub(super) fn FilesFromFormControlState(state: &[Rc<[u16]>]) -> Vec<Rc<[u16]>> {
    let mut paths = Vec::new();
    let mut index = 0;
    while index < state.len() {
        paths.push(File::PathFromControlStateUTF16(state, &mut index));
    }
    paths
}
