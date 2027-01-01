//! ClipboardCommands::Paste (clipboard_commands.cc:486-639,842-887).
//! A single snapshot belongs to this call. Listeners may reenter the editor,
//! so resolve the target again before dispatching the final TextEvent.
use super::{frame::ClipboardCommandsOwner, Source};
use interaction_editing_core::core::editing::{
    commands::clipboard_commands::PrimaryClipboardSnapshot,
    serializers::{markup_import::MarkupSource, selection_markup::RetainedFragment},
};
use interaction_event_dispatch::core::{
    dom::events::event::{EventInterface, EventRef},
    events::{input_event::InputType, text_event::TextEvent},
};
use std::rc::Rc;

pub(super) fn Paste(
    commands: &ClipboardCommandsOwner<'_>,
    snapshot: &PrimaryClipboardSnapshot,
    plain: bool,
) -> Result<bool, &'static str> {
    if !commands.DispatchPaste(snapshot)? || !commands.FrameIsCurrent() || !commands.CanPaste() {
        return Ok(!plain);
    }
    commands.UpdateStyleAndLayoutForEditing()?;
    let menu = commands.Source() == Source::kMenuOrKeyBinding;
    if menu && !commands.SelectionHasFocus() {
        return Ok(!plain);
    }
    let rich = !plain && commands.CanEditRichly();
    // clipboard_commands.cc:610-635. Script skips beforeinput and passes
    // null. Keep the menu transfer local across script and frame reentry.
    let transfer = if menu {
        let transfer = commands.Transfer(snapshot, rich);
        if !commands.DispatchInput(InputType::kInsertFromPaste, Some(transfer.clone()))
            || !commands.FrameIsCurrent()
            || commands.HasActiveEditContext()
        {
            return Ok(true);
        }
        Some(transfer)
    } else {
        None
    };

    let fragment = if rich {
        let Some(fragment) = GetFragmentFromClipboard(commands, snapshot)? else {
            return Ok(true);
        };
        Some(fragment)
    } else {
        None
    };
    let Some(target) = commands.Target() else {
        return Ok(true);
    };
    let dispatch = commands.dispatcher;
    let view = Some(dispatch.KeyboardTargets().WindowView());
    let mut event = match fragment {
        Some((fragment, match_style)) => TextEvent::CreateForFragmentPaste(
            view,
            Rc::new(fragment),
            snapshot.smart_replace,
            match_style,
            transfer,
            dispatch.EventClock(),
        ),
        None => TextEvent::CreateForPlainTextPaste(
            view,
            &snapshot.plain_text.encode_utf16().collect::<Vec<_>>(),
            snapshot.smart_replace,
            dispatch.EventClock(),
        ),
    };
    event.BaseEventMut().SetTrusted(true);
    dispatch.DispatchEvent(&target, EventRef::new(event));
    Ok(true)
}

/// GetFragmentFromClipboard (clipboard_commands.cc:512-554). Only a plain
/// text fallback adopts the destination's style.
fn GetFragmentFromClipboard(
    commands: &ClipboardCommandsOwner<'_>,
    snapshot: &PrimaryClipboardSnapshot,
) -> Result<Option<(RetainedFragment, bool)>, &'static str> {
    use base64::Engine as _;
    let dispatch = commands.dispatcher;
    let target = dispatch.KeyboardTargets().DocumentOwner();
    if let Some(html) = &snapshot.html {
        let markup: Vec<u16> = html.markup.encode_utf16().collect();
        if let Some(fragment) = dispatch
            .ImportMarkup(
                &target,
                &markup,
                MarkupSource::Sanitized {
                    host: dispatch.FrameSelection().MarkupSanitizationHost().as_ref(),
                    offsets: html.fragment_start as usize..html.fragment_end as usize,
                    base_url: &html.source_url,
                },
            )
            .map_err(|_| "ClipboardCommands strict markup sanitization")?
        {
            return Ok(Some((fragment, false)));
        }
    }
    // SystemClipboard::ReadImageAsImageMarkup, clipboard_utilities.cc:98-108.
    if let Some(bytes) = snapshot
        .png
        .as_ref()
        .and_then(|file| file.CachedBytes().ok())
        .filter(|bytes| !bytes.is_empty())
    {
        let markup = format!(
            r#"<img src="data:image/png;base64,{}" alt=""/>"#,
            base64::engine::general_purpose::STANDARD.encode(bytes.as_ref())
        )
        .encode_utf16()
        .collect::<Vec<_>>();
        if let Some(fragment) = dispatch
            .ImportMarkup(&target, &markup, MarkupSource::ClipboardImage)
            .map_err(|_| "ClipboardCommands PNG image markup")?
        {
            return Ok(Some((fragment, false)));
        }
    }
    if snapshot.plain_text.is_empty() {
        return Ok(None);
    }
    // CreatePasteTextFragment updates layout before reading the live range.
    let fragment = dispatch
        .CreatePasteTextFragment(&snapshot.plain_text.encode_utf16().collect::<Vec<_>>())?;
    Ok(Some((fragment, true)))
}
