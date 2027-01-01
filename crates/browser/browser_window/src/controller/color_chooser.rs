//! The browser side of a color input's ColorChooser: WebContentsImpl::
//! OpenColorChooser → WebContentsDelegate::OpenColorChooser, whose chooser
//! reports each picked color (WebContentsImpl::DidChooseColorInColorChooser)
//! and its end (DidEndColorChooser) to the Page's document sequence.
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

use browser::page::{ColorChooserCompletion, Page, PageHostInput, RunColorChooserRequest};
use interaction::embedder::color_chooser::ColorChooserReply;

use crate::controller::page::Command;

/// WebContentsDelegate::OpenColorChooser for `request`.
pub(crate) fn run(
    request: RunColorChooserRequest,
    services: &platform::host::WindowServices,
    reply: TaskRunner<Command>,
    #[cfg(feature = "cdp")] tools: Option<&browser_devtools::DocumentTools>,
) {
    let chooser_id = request.chooser_id;
    let complete = reply.register(|page: &mut Page, completion| {
        page.Apply(PageHostInput::ColorChooserReplied(completion))
    });
    let send = move |color: Option<u32>, end: bool| {
        if let Some(color) = color {
            complete(ColorChooserCompletion { chooser_id, reply: ColorChooserReply::DidChooseColor(color) });
        }
        if end {
            complete(ColorChooserCompletion { chooser_id, reply: ColorChooserReply::DidEndChooser });
        }
    };
    let suggestions: Vec<(u32, String)> = request
        .suggestions
        .iter()
        .map(|suggestion| (suggestion.color, suggestion.label.clone()))
        .collect();
    #[cfg(feature = "cdp")]
    if tools.is_some_and(|tools| tools.color_chooser(&request, &suggestions, Arc::new(send.clone()))) {
        return;
    }
    let completion = platform::host::Reply::new(move |color| send(color, true));
    if let Some(chooser) = &services.color_chooser {
        chooser.choose(request.color, suggestions, completion);
    }
}
