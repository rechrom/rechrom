//! A color input's ColorChooser as the Page completes it: the browser's
//! replies to ColorChooserFactory::OpenColorChooser (ColorChooserClient::
//! DidChooseColor, and the client pipe's disconnect when the chooser ends,
//! ColorChooserUIController::EndChooser). Each reaches the input's frame as
//! `InteractionMutation::ColorChooserReply`, in that frame's turn, while the
//! frame still shows the input's Document.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! third_party/blink/renderer/core/html/forms/color_chooser_ui_controller.cc:
//! 74-105, core/html/forms/color_input_type.cc:341-358,
//! content/browser/web_contents/web_contents_impl.cc:956-1002,7557-7569,
//! 9061-9086.
use super::*;
use interaction::embedder::color_chooser::ColorChooserReply;

#[allow(non_snake_case)]
impl Page {
    /// The browser's color chooser `chooser_id` replied: DidChooseColor
    /// (ColorChooserUIController::DidChooseColor → ColorInputType::
    /// DidChooseColor) or its end (EndChooser → ColorInputType::
    /// DidEndChooser), after which WebContentsImpl::DidEndColorChooser
    /// releases the open chooser. A reply for a chooser that is not the open
    /// one is ignored (its holder is gone, so mojo drops the message).
    pub(super) fn ColorChooserReplied(&mut self, completion: ColorChooserCompletion) -> io::Result<()> {
        let chrome = self.state.ChromeClient();
        let Some(request) = chrome.ShownColorChooser(completion.chooser_id) else {
            return Ok(());
        };
        let applied = self.ApplyColorChooserReply(&request, completion.reply);
        if completion.reply == ColorChooserReply::DidEndChooser {
            chrome.DidEndColorChooser(completion.chooser_id);
        }
        applied?;
        self.Lifecycle().UpdateFrameAndStartVisibleDeferredImages()
    }

    /// One ColorChooserReply turn of the chooser's frame while it still
    /// shows the input's Document.
    fn ApplyColorChooserReply(
        &self,
        request: &RunColorChooserRequest,
        reply: ColorChooserReply,
    ) -> io::Result<()> {
        let frame = request.frame;
        let current = self
            .state
            .FrameTree()
            .FrameOrMain(frame)
            .and_then(|local| local.CurrentDocument())
            .is_some_and(|doc| {
                doc.engines.document.borrow().GetDocument().RootHandle().Identity()
                    == request.document_identity
            });
        if !current {
            return Ok(());
        }
        let input = request.input;
        let applied = self.state.WithFrameTurn(frame, |engine, document, script| {
            engine.Apply(
                frame,
                interaction::mutation::InteractionMutation::ColorChooserReply { input, reply },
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
