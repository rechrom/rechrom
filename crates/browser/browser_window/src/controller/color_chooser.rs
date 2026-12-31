//! The browser side of a color input's ColorChooser: WebContentsImpl::
//! OpenColorChooser → WebContentsDelegate::OpenColorChooser, whose chooser
//! reports each picked color (WebContentsImpl::DidChooseColorInColorChooser)
//! and its end (DidEndColorChooser) to the Page's document sequence as
//! `Command::ColorChooserReplied`.
//!
//! The chooser is one of:
//! - DevTools' held chooser while the Rechrom extension
//!   `Page.setInterceptColorChooserDialog` is enabled (answered by
//!   `Page.handleColorChooser`; Chromium DevTools has no color chooser
//!   interception);
//! - Windows: the common color dialog (ChooseColorW, comdlg32) on its own
//!   thread, as Chromium's former ColorChooserWin did (the desktop chooser at
//!   the pinned revision is Blink's color_picker.js PagePopup,
//!   ColorChooserPopupUIController, which Rechrom does not translate);
//! - otherwise none: a displayless host, and for now macOS
//!   (NSColorPanel) and Linux, end the chooser at once without a color, as
//!   headless Chrome's picker produces no color.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! content/browser/web_contents/web_contents_impl.cc:956-1002,7557-7569,
//! 9061-9086; third_party/blink/public/mojom/choosers/color_chooser.mojom.
use browser_renderer::TaskRunner;
#[cfg(feature = "cdp")]
use std::sync::Arc;

use browser::page::{ColorChooserCompletion, RunColorChooserRequest};
use interaction::embedder::color_chooser::ColorChooserReply;

use crate::controller::page_runtime::Command;

/// WebContentsDelegate::OpenColorChooser for `request`.
pub(crate) fn run(
    request: RunColorChooserRequest,
    services: &platform::host::WindowServices,
    reply: TaskRunner<Command>,
    #[cfg(feature = "cdp")] inspector: &crate::inspection::Inspector,
) {
    let chooser_id = request.chooser_id;
    let send = move |reply_sender: &TaskRunner<Command>, color: Option<u32>, end: bool| {
        if let Some(color) = color {
            let _ = reply_sender.send(Command::ColorChooserReplied(ColorChooserCompletion {
                chooser_id,
                reply: ColorChooserReply::DidChooseColor(color),
            }));
        }
        if end {
            let _ = reply_sender.send(Command::ColorChooserReplied(ColorChooserCompletion {
                chooser_id,
                reply: ColorChooserReply::DidEndChooser,
            }));
        }
    };
    // IdentifiersFactory::FrameId: "1" is the main frame, the frame token
    // names a child frame (as Page.fileChooserOpened reports it).
    #[cfg(feature = "cdp")]
    let frame_id = if request.is_main_frame {
        "1".to_owned()
    } else {
        request.frame.to_string()
    };
    let suggestions: Vec<(u32, String)> = request
        .suggestions
        .iter()
        .map(|suggestion| (suggestion.color, suggestion.label.clone()))
        .collect();
    #[cfg(feature = "cdp")]
    let devtools_reply = {
        let reply = reply.clone();
        Arc::new(move |color: Option<u32>, end: bool| send(&reply, color, end))
    };
    #[cfg(feature = "cdp")]
    if inspector.report_color_chooser_opened(
        chooser_id,
        &frame_id,
        request.input,
        request.color,
        &suggestions,
        devtools_reply,
    ) {
        return;
    }
    let completion = platform::host::Reply::new(move |color| send(&reply, color, true));
    if let Some(chooser) = &services.color_chooser {
        chooser.choose(request.color, suggestions, completion);
    }
}
