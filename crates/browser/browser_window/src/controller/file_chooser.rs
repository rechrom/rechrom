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

use browser::page::{FileChooserCompletion, Page, PageHostInput, RunFileChooserRequest};
use super::page::Command;
use platform::host::{Reply, WindowServices};

/// FileSelectHelper::RunFileChooser for `request`: the dialog runs on its own
/// thread (FileSelectHelper's dialog task runner); the reply is posted to the
/// Page's document sequence.
pub(crate) fn run(
    request: RunFileChooserRequest,
    services: &WindowServices,
    reply: TaskRunner<Command>,
) {
    let request_id = request.request_id;
    let complete = reply.register(|page: &mut Page, completion| {
        page.Apply(PageHostInput::FileChooserCompleted(completion))
    });
    let completion = Reply::new(move |result| {
        complete(FileChooserCompletion { request_id, result });
    });
    if let Some(chooser) = &services.file_chooser {
        chooser.choose(request.params, completion);
    }
}

/// FileChooser::EnumerateChosenDirectory for DOM.setFileInputFiles on a
/// webkitdirectory input (file_input_type.cc:522-530): the files under
/// `directory` are enumerated off the document sequence.
#[cfg(feature = "cdp")]
fn enumerate_for_input(
    services: &WindowServices,
    frame: Option<u64>,
    input: u64,
    directory: String,
    reply: TaskRunner<Command>,
) {
    let complete = reply.register(|page: &mut Page, (frame, input, result)| {
        page.Apply(PageHostInput::SetFileInputDirectoryFiles(frame, input, result))
    });
    let send = move |result| {
        complete((frame, input, result));
    };
    services.files.enumerate_folder(directory, Reply::new(send));
}

/// InspectorDOMAgent::setFileInputFiles (inspector_dom_agent.cc:1789-1811)
/// on this Page: the node is a DOM node id of the frame's current Document
/// or, as a Rechrom extension, the `id` attribute of a main-frame element.
/// A webkitdirectory input's directory is enumerated off this sequence and
/// applied when the enumeration returns.
#[cfg(feature = "cdp")]
pub(super) fn set_file_input_files(
    services: &platform::host::WindowServices,
    page: &mut Page,
    request: crate::inspection::FileInputFiles,
    wake: &TaskRunner<Command>,
) -> Result<(), String> {
    let (frame, input) = match (request.backend_node_id, &request.element_id) {
        (Some(node), _) => (request.frame_id, node),
        (None, Some(id)) => {
            (None, super::page_dom::find_id(page, id).ok_or("Could not find node with given id")?)
        }
        (None, None) => return Err("Either backendNodeId or elementId must be specified".into()),
    };
    match page.SetFileInputFiles(frame, input, request.files).map_err(|error| error.to_string())? {
        browser::page::SetFileInputFilesOutcome::Done => Ok(()),
        browser::page::SetFileInputFilesOutcome::NotFileInput => {
            Err("Node is not a file input element".into())
        }
        browser::page::SetFileInputFilesOutcome::EnumerateDirectory { directory } => {
            enumerate_for_input(
                services,
                frame,
                input,
                directory,
                wake.clone(),
            );
            Ok(())
        }
    }
}
