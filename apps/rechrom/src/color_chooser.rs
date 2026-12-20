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
use std::sync::{mpsc, Arc};

use browser::page::{ColorChooserCompletion, RunColorChooserRequest};
use interaction::embedder::color_chooser::ColorChooserReply;

use crate::page_runtime::Command;

/// WebContentsDelegate::OpenColorChooser for `request`.
pub(crate) fn run(request: RunColorChooserRequest, native_window: bool, reply: mpsc::Sender<Command>) {
    let chooser_id = request.chooser_id;
    let send = move |reply_sender: &mpsc::Sender<Command>, color: Option<u32>, end: bool| {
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
    let devtools_reply = {
        let reply = reply.clone();
        Arc::new(move |color: Option<u32>, end: bool| send(&reply, color, end))
    };
    if devtools::report_color_chooser_opened(
        chooser_id,
        &frame_id,
        request.input,
        request.color,
        &suggestions,
        devtools_reply,
    ) {
        return;
    }
    if !native_window {
        send(&reply, None, true);
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("color-chooser".into())
        .spawn({
            let reply = reply.clone();
            move || {
                let color = platform::choose_color(request.color, &suggestions);
                send(&reply, color, true);
            }
        });
    if spawned.is_err() {
        send(&reply, None, true);
    }
}

#[cfg(windows)]
mod platform {
    //! The common color dialog (commdlg.h ChooseColorW), shown fully open
    //! with the input's color selected and its datalist suggestions as the
    //! custom colors.
    use std::ffi::c_void;
    use std::ptr;

    /// CHOOSECOLORW (commdlg.h).
    #[repr(C)]
    struct ChooseColorParams {
        l_struct_size: u32,
        hwnd_owner: *mut c_void,
        h_instance: *mut c_void,
        rgb_result: u32,
        lp_cust_colors: *mut u32,
        flags: u32,
        l_cust_data: isize,
        lpfn_hook: *const c_void,
        lp_template_name: *const u16,
    }
    const CC_RGBINIT: u32 = 0x1;
    const CC_FULLOPEN: u32 = 0x2;
    const CC_ANYCOLOR: u32 = 0x100;

    #[link(name = "comdlg32")]
    extern "system" {
        fn ChooseColorW(params: *mut ChooseColorParams) -> i32;
    }

    /// SkColor (0xAARRGGBB) → COLORREF (0x00BBGGRR).
    fn to_colorref(color: u32) -> u32 {
        let r = (color >> 16) & 0xFF;
        let g = (color >> 8) & 0xFF;
        let b = color & 0xFF;
        r | (g << 8) | (b << 16)
    }
    /// COLORREF → opaque SkColor.
    fn from_colorref(color: u32) -> u32 {
        let r = color & 0xFF;
        let g = (color >> 8) & 0xFF;
        let b = (color >> 16) & 0xFF;
        0xFF00_0000 | (r << 16) | (g << 8) | b
    }

    /// The chosen color, None when the dialog was dismissed.
    pub(super) fn choose_color(initial: u32, suggestions: &[(u32, String)]) -> Option<u32> {
        // The dialog's sixteen custom colors: the suggestions first, then
        // white.
        let mut custom = [0x00FF_FFFFu32; 16];
        for (slot, (color, _)) in custom.iter_mut().zip(suggestions) {
            *slot = to_colorref(*color);
        }
        let mut params = ChooseColorParams {
            l_struct_size: std::mem::size_of::<ChooseColorParams>() as u32,
            // Gap: no owner window, so the dialog is not modal to the
            // browser window.
            hwnd_owner: ptr::null_mut(),
            h_instance: ptr::null_mut(),
            rgb_result: to_colorref(initial),
            lp_cust_colors: custom.as_mut_ptr(),
            flags: CC_RGBINIT | CC_FULLOPEN | CC_ANYCOLOR,
            l_cust_data: 0,
            lpfn_hook: ptr::null(),
            lp_template_name: ptr::null(),
        };
        let chosen = unsafe { ChooseColorW(&mut params) };
        (chosen != 0).then(|| from_colorref(params.rgb_result))
    }
}

#[cfg(not(windows))]
mod platform {
    //! Gap: the macOS (NSColorPanel) and Linux choosers are not translated;
    //! the chooser ends without a color.
    pub(super) fn choose_color(_initial: u32, _suggestions: &[(u32, String)]) -> Option<u32> {
        None
    }
}
