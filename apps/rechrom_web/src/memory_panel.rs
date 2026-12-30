//! The UI worker owns this browser-wide panel. Dropping the handle closes
//! only its own mount, even if a different tool has since taken the sidebar.
use super::{BROWSER, INPUT};

// The compact host readout only needs the existing live-block counter.
// Avoid walking and serializing every allocator while the panel is closed.
#[no_mangle]
pub extern "C" fn memory_usage() -> isize {
    super::wasi_heap::usable_bytes()
}

#[no_mangle]
pub extern "C" fn memory_open(session: u32) -> bool {
    let Ok(html) = String::from_utf8(INPUT.take()) else {
        return false;
    };
    if session == 0 || html.is_empty() {
        return false;
    }
    BROWSER.with_borrow_mut(|browser| {
        let Some(browser) = browser else { return false };
        let Ok(page) = browser.app.mount_memory_panel(html, session) else {
            return false;
        };
        browser.memory_panel = Some((session, page));
        true
    })
}

#[no_mangle]
pub extern "C" fn memory_reply(session: u32) {
    BROWSER.with_borrow(|browser| {
        if let Some((current, page)) = browser.as_ref().and_then(|b| b.memory_panel.as_ref()) {
            if session == *current {
                if let Ok(message) = String::from_utf8(INPUT.take()) {
                    let _ = page.send_message(message);
                }
            }
        }
    });
}

#[no_mangle]
pub extern "C" fn memory_close(session: u32) {
    BROWSER.with_borrow_mut(|browser| {
        if let Some(browser) = browser {
            if browser.memory_panel.as_ref().is_some_and(|(id, _)| *id == session) {
                browser.memory_panel = None;
            }
        }
    });
}
