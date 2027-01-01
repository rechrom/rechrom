//! A file input's FileChooser as the Page completes it: the browser's reply
//! to FileChooser::OpenFileChooser (FileChooser::DidChooseFiles, then
//! DidCloseChooser → ChromeClientImpl::DidCompleteFileChooser), and
//! DevTools' DOM.setFileInputFiles (InspectorDOMAgent::setFileInputFiles →
//! HTMLInputElement::SetFilesFromPaths). Both reach the input's frame as
//! `InteractionMutation::FilesChosen`, in that frame's turn, while the frame
//! still shows the input's Document.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/html/forms/file_chooser.cc:76-141,
//! core/html/forms/file_input_type.cc:480-553,
//! core/inspector/inspector_dom_agent.cc:1789-1811,
//! core/page/chrome_client_impl.cc:850-892.
use super::*;
use interaction::embedder::file_chooser::FileChooserResult;

/// What DOM.setFileInputFiles asks of its host after the Page checked the
/// node (inspector_dom_agent.cc:1800-1809, file_input_type.cc:532-553).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetFileInputFilesOutcome {
    /// The files were set (or `paths` was empty).
    Done,
    /// "Node is not a file input element" (inspector_dom_agent.cc:
    /// 1800-1804), or no such node in the frame's current Document.
    NotFileInput,
    /// A webkitdirectory input: FileInputType::SetFilesFromDirectory
    /// (file_input_type.cc:522-530) asks the browser to enumerate
    /// `directory` (FileChooser::EnumerateChosenDirectory); the host replies
    /// with `Page::SetFileInputDirectoryFiles`.
    EnumerateDirectory { directory: String },
}

#[allow(non_snake_case)]
impl Page {
    /// FileChooser::DidChooseFiles (file_chooser.cc:113-124) for the shown
    /// chooser `request_id`: FilesChosen, or FileChooserCanceled without a
    /// result (FilePickerEventsFix is stable), then DidCloseChooser's
    /// ChromeClientImpl::DidCompleteFileChooser, which shows the next queued
    /// chooser. A reply for a chooser that is not the shown one is ignored.
    pub(super) fn FileChooserCompleted(&mut self, completion: FileChooserCompletion) -> io::Result<()> {
        let chrome = self.state.ChromeClient();
        let Some(request) = chrome.ShownFileChooser(completion.request_id) else {
            return Ok(());
        };
        let applied = self.ApplyFilesChosen(
            request.frame,
            Some(request.document_identity),
            request.input,
            completion.result,
            true,
        );
        chrome.DidCompleteFileChooser(completion.request_id);
        applied?;
        self.Lifecycle().UpdateFrameAndStartVisibleDeferredImages()
    }

    /// InspectorDOMAgent::setFileInputFiles (inspector_dom_agent.cc:
    /// 1789-1811) for the node `input` of `frame`'s current Document (the
    /// main frame when None): HTMLInputElement::SetFilesFromPaths →
    /// FileInputType::SetFilesFromPaths (file_input_type.cc:532-553). The
    /// single-file input takes the first path only; no FileChooser is
    /// connected, so an unchanged selection dispatches `cancel`.
    pub fn SetFileInputFiles(
        &mut self,
        frame: Option<u64>,
        input: u64,
        paths: Vec<String>,
    ) -> io::Result<SetFileInputFilesOutcome> {
        let frame = frame.unwrap_or(self.state.FrameTree().root);
        let Some((directory, multiple)) = self.FileInputAttributes(frame, input) else {
            return Ok(SetFileInputFilesOutcome::NotFileInput);
        };
        let Some(first) = paths.first().cloned() else {
            return Ok(SetFileInputFilesOutcome::Done);
        };
        if directory {
            return Ok(SetFileInputFilesOutcome::EnumerateDirectory { directory: first });
        }
        let paths = if multiple { paths } else { vec![first] };
        let result = FileChooserResult {
            files: paths
                .into_iter()
                .map(|file_path| interaction::embedder::file_chooser::NativeFileInfo {
                    file_path,
                    ..Default::default()
                })
                .collect(),
            base_directory: String::new(),
        };
        self.ApplyFilesChosen(frame, None, input, Some(result), false)?;
        self.Lifecycle().UpdateFrameAndStartVisibleDeferredImages()?;
        Ok(SetFileInputFilesOutcome::Done)
    }

    /// FileChooser::EnumerateChosenDirectory's reply for a webkitdirectory
    /// input DOM.setFileInputFiles named (file_input_type.cc:522-530): the
    /// enumerated files under `base_directory`, through FilesChosen with the
    /// chooser connected (file_chooser.cc:95-124).
    pub(super) fn SetFileInputDirectoryFiles(
        &mut self,
        frame: Option<u64>,
        input: u64,
        result: Option<FileChooserResult>,
    ) -> io::Result<()> {
        let frame = frame.unwrap_or(self.state.FrameTree().root);
        self.ApplyFilesChosen(frame, None, input, result, true)?;
        self.Lifecycle().UpdateFrameAndStartVisibleDeferredImages()
    }

    /// The `webkitdirectory` and `multiple` attributes of the file input
    /// `input` in `frame`'s current Document; None when it is not one.
    fn FileInputAttributes(&self, frame: u64, input: u64) -> Option<(bool, bool)> {
        let doc = self.state.FrameTree().FrameOrMain(frame)?.CurrentDocument()?;
        let owner = doc.engines.document.borrow();
        let document = owner.GetDocument();
        let index = document.FindNodeById(input)?;
        if document.InputType(index) != Some(dom::persistent_document::DOMInputType::kFile) {
            return None;
        }
        let node = document.Node(index);
        Some((
            node.FindAttribute("webkitdirectory").is_some(),
            node.FindAttribute("multiple").is_some(),
        ))
    }

    /// One FilesChosen turn of `frame` while it still shows the Document
    /// `document_identity` (any current Document when None), with the Page's
    /// native File reader.
    fn ApplyFilesChosen(
        &self,
        frame: u64,
        document_identity: Option<u128>,
        input: u64,
        result: Option<FileChooserResult>,
        connected_chooser: bool,
    ) -> io::Result<()> {
        let current = self
            .state
            .FrameTree()
            .FrameOrMain(frame)
            .and_then(|local| local.CurrentDocument())
            .is_some_and(|doc| {
                document_identity.is_none_or(|identity| {
                    doc.engines.document.borrow().GetDocument().RootHandle().Identity() == identity
                })
            });
        if !current {
            return Ok(());
        }
        let reader = self.state.ChromeClient().native_file_reader.borrow().clone();
        let applied = self.state.WithFrameTurn(frame, |engine, document, script| {
            engine.Apply(
                frame,
                interaction::mutation::InteractionMutation::FilesChosen {
                    input,
                    result,
                    reader,
                    connected_chooser,
                },
                interaction::mutation::TurnScope::Document(document).WithScript(script),
            )
        });
        match applied {
            None | Some(Ok(_)) | Some(Err(interaction::output::InteractionError::DetachedFrame)) => {
                Ok(())
            }
            Some(Err(error)) => Err(io::Error::other(error.to_string())),
        }
    }
}
