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
use browser_renderer::TaskRunner;

use browser::page::{FileChooserCompletion, RunFileChooserRequest};
use platform::host::{Reply, WindowServices};

/// FileSelectHelper::RunFileChooser for `request`: the dialog runs on its own
/// thread (FileSelectHelper's dialog task runner); the reply is posted to the
/// Page's document sequence as `Command::FileChooserCompleted`.
pub(crate) fn run(
    request: RunFileChooserRequest,
    services: &WindowServices,
    reply: TaskRunner<crate::controller::page_runtime::Command>,
) {
    let request_id = request.request_id;
    let completion = Reply::new(move |result| {
        let _ = reply.send(crate::controller::page_runtime::Command::FileChooserCompleted(
            FileChooserCompletion { request_id, result },
        ));
    });
    if let Some(chooser) = &services.file_chooser {
        chooser.choose(request.params, completion);
    }
}

/// FileChooser::EnumerateChosenDirectory for DOM.setFileInputFiles on a
/// webkitdirectory input (file_input_type.cc:522-530): the files under
/// `directory`, enumerated off the document sequence, return as
/// `Command::FileInputDirectoryFiles`.
pub(crate) fn enumerate_for_input(
    services: &WindowServices,
    frame: Option<u64>,
    input: u64,
    directory: String,
    reply: TaskRunner<crate::controller::page_runtime::Command>,
) {
    let send = move |result| {
        let _ = reply.send(crate::controller::page_runtime::Command::FileInputDirectoryFiles {
            frame,
            input,
            result,
        });
    };
    services.files.enumerate_folder(directory, Reply::new(send));
}
